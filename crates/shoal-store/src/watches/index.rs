use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{Batch, Interest, Key, Kind, Route, State};
use crate::claims::ClaimsKind;

#[derive(Clone, Copy)]
pub(super) struct Mapping {
    source: &'static str,
    target: &'static str,
    route: TypeId,
    affected: fn(&State, &State, &Key) -> Vec<Key>,
}

impl Mapping {
    pub fn of<R: Route>() -> Self {
        Self {
            source: R::Source::NAME,
            target: R::Target::NAME,
            route: TypeId::of::<R>(),
            affected: R::affected,
        }
    }
}

pub(super) enum Impact<'a> {
    Key(&'static str, &'a Key),
    Rebuild,
}

#[derive(Default)]
pub(super) struct Index {
    kinds: HashMap<&'static str, BTreeMap<TypeId, Targets>>,
}

struct Targets {
    mapping: Mapping,
    all: BTreeSet<usize>,
    keys: HashMap<Key, BTreeSet<usize>>,
}

impl Index {
    pub fn register(&mut self, id: usize, interests: &[Interest]) {
        for interest in interests {
            let mapping = interest.mapping;
            let routes = self.kinds.entry(mapping.source).or_default();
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
            let Some(routes) = self.kinds.get_mut(mapping.source) else {
                continue;
            };
            if let Some(targets) = routes.get_mut(&mapping.route) {
                targets.remove(id, &interest.key);
                if targets.all.is_empty() && targets.keys.is_empty() {
                    routes.remove(&mapping.route);
                }
            }
            if routes.is_empty() {
                self.kinds.remove(mapping.source);
            }
        }
    }

    pub fn route(&self, before: &State, batch: &Batch, mut send: impl FnMut(usize, Impact<'_>)) {
        for (kind, key) in &batch.changed {
            if *kind == ClaimsKind::NAME {
                continue;
            }
            if let Some(routes) = self.kinds.get(kind) {
                for targets in routes.values() {
                    targets.route(before, &batch.state, key, &mut send);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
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
        key: &Key,
        send: &mut impl FnMut(usize, Impact<'_>),
    ) {
        // SQLite already committed. A faulty mapping cannot undo the write
        // or prevent publication to the other consumers.
        let affected = || (self.mapping.affected)(before, after, key);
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
