use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

use crate::Key;
use crate::claims::ClaimsKind;
use crate::kinds::Kind;

mod index;
use index::Index;

const MAX_PENDING: usize = 512;

pub struct Interest {
    kind: &'static str,
    key: Option<Key>,
}

impl Interest {
    pub fn all<K: Kind>() -> Self {
        Self {
            kind: K::NAME,
            key: None,
        }
    }

    pub fn one<K: Kind>(key: Key) -> Self {
        Self {
            kind: K::NAME,
            key: Some(key),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Changes {
    Keys(HashSet<(&'static str, Key)>),
    Rebuild,
}

#[derive(Default)]
struct Pending {
    changes: Option<Changes>,
    ready: Arc<Notify>,
}

impl Pending {
    fn record(&mut self, kind: &'static str, key: &Key) -> Option<Arc<Notify>> {
        let changes = self
            .changes
            .get_or_insert_with(|| Changes::Keys(HashSet::new()));
        let Changes::Keys(keys) = changes else {
            return None;
        };
        let wake = keys.is_empty();
        keys.insert((kind, key.clone()));
        if keys.len() > MAX_PENDING {
            *changes = Changes::Rebuild;
        }
        wake.then(|| self.ready.clone())
    }
}

#[derive(Default)]
struct Registry {
    next_id: usize,
    index: Index,
    pending: HashMap<usize, Pending>,
}

impl Registry {
    fn route(&mut self, changed: &[(&'static str, Key)]) -> Vec<Arc<Notify>> {
        let mut wake = Vec::new();
        for (kind, key) in changed {
            if *kind == ClaimsKind::NAME {
                continue;
            }
            for id in self.index.matching(kind, key) {
                let pending = self.pending.get_mut(id).expect("registered watch");
                wake.extend(pending.record(kind, key));
            }
        }
        wake
    }
}

#[derive(Default)]
pub(crate) struct Watchers(Arc<Mutex<Registry>>);

impl Watchers {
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

    pub fn publish(&self, changed: &[(&'static str, Key)]) {
        let wake = self.0.lock().unwrap().route(changed);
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
