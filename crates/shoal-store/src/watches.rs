use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::subscriptions::changes::Affected;
use tokio::sync::Notify;

use crate::kinds::Kind;
use crate::{Batch, Key, State};

mod index;
use index::{Impact, Index, Mapping};

const MAX_PENDING: usize = 512;

/// The source kind's owner maps a change to target keys using both
/// snapshots. This runs on the store thread and must perform no I/O.
pub trait Route: 'static {
    type Source: Kind;
    type Target: Kind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key>;
}

impl<K: Kind> Route for K {
    type Source = K;
    type Target = K;

    fn affected(_: &State, _: &State, key: &Key) -> Vec<Key> {
        vec![key.clone()]
    }
}

struct BySpace<K>(std::marker::PhantomData<K>);

impl<K: Kind> Route for BySpace<K> {
    type Source = K;
    type Target = crate::space_records::SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| K::space(state.get::<K>(key)?))
            .map(|id| Key::new(id.as_str()))
            .collect()
    }
}

/// Maps the subjects a change of any kind affects, as its kind's
/// `affects` declares them for subscriptions, to target keys. This runs on
/// the store thread for every changed record and must perform no I/O.
pub trait Declared: 'static {
    type Target: Kind;

    /// Whether it maps the changes of the kind named `kind`, so a consumer
    /// can route a kind whose declared subjects are too coarse for it
    /// through a [`Route`] of its own.
    fn follows(_kind: &str) -> bool {
        true
    }

    fn affected(before: &State, after: &State, affected: Vec<Affected>) -> Vec<Key>;
}

/// What depends on a space, as the owner of the dependency finds it, for
/// a route from another kind's records of that space.
pub trait SpaceDependents: 'static {
    type Target: Kind;

    fn dependents(state: &State, space: &SpaceId) -> Vec<Key>;
}

struct OfSpace<K, D>(std::marker::PhantomData<(K, D)>);

impl<K: Kind, D: SpaceDependents> Route for OfSpace<K, D> {
    type Source = K;
    type Target = D::Target;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let mut keys: Vec<Key> = [before, after]
            .into_iter()
            .flat_map(|state| {
                let space = state.get::<K>(key).and_then(K::space);
                space.map(|space| D::dependents(state, &space))
            })
            .flatten()
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }
}

pub struct Interest {
    mapping: Mapping,
    key: Option<Key>,
}

impl Interest {
    pub fn in_space<K: Kind>(id: &SpaceId) -> Self {
        Self::one::<BySpace<K>>(Key::new(id.as_str()))
    }

    /// Each change of a `K` record, as the spaces it belonged to before
    /// and after the commit.
    pub fn in_any_space<K: Kind>() -> Self {
        Self::all::<BySpace<K>>()
    }

    /// Every change to a record of `K` reaches what `D` finds depending
    /// on the record's space, before and after the commit.
    pub fn space_dependents<K: Kind, D: SpaceDependents>() -> Self {
        Self::all::<OfSpace<K, D>>()
    }

    pub fn all<R: Route>() -> Self {
        Self {
            mapping: Mapping::of::<R>(),
            key: None,
        }
    }

    /// Every change of every kind, mapped through `D`.
    pub fn declared<D: Declared>() -> Self {
        Self {
            mapping: Mapping::declared::<D>(),
            key: None,
        }
    }

    pub fn one<R: Route>(key: Key) -> Self {
        Self {
            mapping: Mapping::of::<R>(),
            key: Some(key),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Changes {
    Keys(HashSet<(&'static str, Key)>),
    Rebuild,
}

impl Changes {
    /// Both sets of changes, as one drain would have returned them.
    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Keys(mut first), Self::Keys(second)) => {
                first.extend(second);
                if first.len() > MAX_PENDING {
                    return Self::Rebuild;
                }
                Self::Keys(first)
            }
            _ => Self::Rebuild,
        }
    }
}

#[derive(Default)]
struct Pending {
    changes: Option<Changes>,
    ready: Arc<Notify>,
}

impl Pending {
    fn record(&mut self, impact: Impact<'_>) -> Option<Arc<Notify>> {
        let wake = self.changes.is_none();
        match impact {
            Impact::Key(kind, key) => self.insert(kind, key),
            Impact::Rebuild => self.changes = Some(Changes::Rebuild),
        }
        wake.then(|| self.ready.clone())
    }

    fn insert(&mut self, kind: &'static str, key: &Key) {
        let changes = self
            .changes
            .get_or_insert_with(|| Changes::Keys(HashSet::new()));
        if let Changes::Keys(keys) = changes {
            keys.insert((kind, key.clone()));
            if keys.len() > MAX_PENDING {
                *changes = Changes::Rebuild;
            }
        }
    }
}

#[derive(Default)]
struct Registry {
    next_id: usize,
    index: Index,
    pending: HashMap<usize, Pending>,
}

impl Registry {
    fn route(&mut self, before: &State, batch: &Batch) -> Vec<Arc<Notify>> {
        let mut wake = Vec::new();
        self.index.route(before, batch, |id, impact| {
            let pending = self.pending.get_mut(&id).expect("registered watch");
            wake.extend(pending.record(impact));
        });
        wake
    }
}

#[derive(Default)]
pub(crate) struct Watchers(Arc<Mutex<Registry>>);

impl Watchers {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn count(&self) -> usize {
        self.0.lock().unwrap().pending.len()
    }

    pub fn register(&self, interests: impl IntoIterator<Item = Interest>) -> Watch {
        let interests: Vec<_> = interests.into_iter().collect();
        let pending = Pending::default();
        let ready = pending.ready.clone();
        let mut registry = self.0.lock().unwrap();
        let id = registry.next_id;
        registry.next_id += 1;
        registry.index.register(id, &interests);
        registry.pending.insert(id, pending);
        Watch {
            registry: self.0.clone(),
            id,
            interests,
            ready,
        }
    }

    pub fn publish(&self, before: &State, batch: &Batch) {
        let wake = self.0.lock().unwrap().route(before, batch);
        for ready in wake {
            ready.notify_one();
        }
    }
}

pub struct Watch {
    registry: Arc<Mutex<Registry>>,
    id: usize,
    interests: Vec<Interest>,
    ready: Arc<Notify>,
}

impl Watch {
    pub fn drain(&mut self) -> Option<Changes> {
        let mut registry = self.registry.lock().unwrap();
        registry
            .pending
            .get_mut(&self.id)
            .expect("registered watch")
            .changes
            .take()
    }

    /// Wait until changes are pending, and leave them for [`Self::drain`].
    pub async fn ready(&mut self) {
        loop {
            if self.pending() {
                return;
            }
            self.ready.notified().await;
        }
    }

    fn pending(&self) -> bool {
        let registry = self.registry.lock().unwrap();
        let pending = registry.pending.get(&self.id).expect("registered watch");
        pending.changes.is_some()
    }

    pub async fn changed(&mut self) -> Changes {
        loop {
            if let Some(changes) = self.drain() {
                return changes;
            }
            self.ready.notified().await;
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let mut registry = self.registry.lock().unwrap();
        registry.index.remove(self.id, &self.interests);
        registry.pending.remove(&self.id);
    }
}

#[cfg(test)]
mod tests;
