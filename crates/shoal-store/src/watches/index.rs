use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{Batch, Declared, Interest, Key, Kind, Route, State};
use crate::claims::ClaimsKind;

type Mapper = fn(&State, &State, &'static str, &Key) -> Vec<Key>;

#[derive(Clone, Copy)]
pub(super) struct Mapping {
    /// None for a mapping of every kind.
    source: Option<&'static str>,
    target: &'static str,
    route: TypeId,
    affected: Mapper,
}

impl Mapping {
    pub fn of<R: Route>() -> Self {
        Self {
            source: Some(R::Source::NAME),
            target: R::Target::NAME,
            route: TypeId::of::<R>(),
            affected: routed::<R>,
        }
    }

    pub fn declared<D: Declared>() -> Self {
        Self {
            source: None,
            target: D::Target::NAME,
            route: TypeId::of::<D>(),
            affected: declared::<D>,
        }
    }
}

fn routed<R: Route>(before: &State, after: &State, _: &'static str, key: &Key) -> Vec<Key> {
    R::affected(before, after, key)
}

fn declared<D: Declared>(before: &State, after: &State, kind: &'static str, key: &Key) -> Vec<Key> {
    if !D::follows(kind) {
        return Vec::new();
    }
    D::affected(before, after, crate::affected(before, after, kind, key))
}

pub(super) enum Impact<'a> {
    Key(&'static str, &'a Key),
    Rebuild,
}

#[derive(Default)]
pub(super) struct Index {
    kinds: HashMap<&'static str, Routes>,
    every: Routes,
}

type Routes = BTreeMap<TypeId, Targets>;

struct Targets {
    mapping: Mapping,
    all: BTreeSet<usize>,
    keys: HashMap<Key, BTreeSet<usize>>,
}

impl Index {
    pub fn register(&mut self, id: usize, interests: &[Interest]) {
        for interest in interests {
            let mapping = interest.mapping;
            let routes = match mapping.source {
                Some(source) => self.kinds.entry(source).or_default(),
                None => &mut self.every,
            };
            let targets = routes.entry(mapping.route).or_insert_with(|| Targets {
                mapping,
                all: BTreeSet::new(),
                keys: HashMap::new(),
            });
            targets.register(id, &interest.key);
        }
    }

    pub fn remove(&mut self, id: usize, interests: &[Interest]) {
        for interest in interests {
            let mapping = interest.mapping;
            let Some(source) = mapping.source else {
                remove_from(&mut self.every, id, interest);
                continue;
            };
            let Some(routes) = self.kinds.get_mut(source) else {
                continue;
            };
            remove_from(routes, id, interest);
            if routes.is_empty() {
                self.kinds.remove(source);
            }
        }
    }

    pub fn route(&self, before: &State, batch: &Batch, mut send: impl FnMut(usize, Impact<'_>)) {
        for (kind, key) in &batch.changed {
            if *kind == ClaimsKind::NAME {
                continue;
            }
            let routes = self.kinds.get(kind).into_iter().chain([&self.every]);
            for targets in routes.flat_map(BTreeMap::values) {
                targets.route(before, &batch.state, kind, key, &mut send);
            }
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty() && self.every.is_empty()
    }
}

fn remove_from(routes: &mut Routes, id: usize, interest: &Interest) {
    let route = interest.mapping.route;
    if let Some(targets) = routes.get_mut(&route) {
        targets.remove(id, &interest.key);
        if targets.all.is_empty() && targets.keys.is_empty() {
            routes.remove(&route);
        }
    }
}

impl Targets {
    fn register(&mut self, id: usize, key: &Option<Key>) {
        let watches = match key {
            Some(key) => self.keys.entry(key.clone()).or_default(),
            None => &mut self.all,
        };
        watches.insert(id);
    }

    fn remove(&mut self, id: usize, key: &Option<Key>) {
        let Some(key) = key else {
            self.all.remove(&id);
            return;
        };
        if let Some(watches) = self.keys.get_mut(key) {
            watches.remove(&id);
            if watches.is_empty() {
                self.keys.remove(key);
            }
        }
    }

    fn route(
        &self,
        before: &State,
        after: &State,
        kind: &'static str,
        key: &Key,
        send: &mut impl FnMut(usize, Impact<'_>),
    ) {
        // SQLite already committed. A faulty mapping cannot undo the write
        // or prevent publication to the other consumers.
        let affected = || (self.mapping.affected)(before, after, kind, key);
        let Ok(keys) = catch_unwind(AssertUnwindSafe(affected)) else {
            for id in self.all.iter().chain(self.keys.values().flatten()) {
                send(*id, Impact::Rebuild);
            }
            return;
        };
        for key in keys {
            let specific = self.keys.get(&key).into_iter().flatten();
            for id in self.all.iter().chain(specific) {
                send(*id, Impact::Key(self.mapping.target, &key));
            }
        }
    }
}
