use std::collections::{BTreeSet, HashMap};

use super::{Interest, Key};

#[derive(Default)]
pub(super) struct Index {
    kinds: HashMap<&'static str, Targets>,
}

type Targets = HashMap<Option<Key>, BTreeSet<usize>>;

impl Index {
    pub fn register(&mut self, id: usize, interests: &[Interest]) {
        for interest in interests {
            let targets = self.kinds.entry(interest.kind).or_default();
            targets.entry(interest.key.clone()).or_default().insert(id);
        }
    }

    pub fn remove(&mut self, id: usize, interests: &[Interest]) {
        for interest in interests {
            let Some(targets) = self.kinds.get_mut(interest.kind) else {
                continue;
            };
            if let Some(watches) = targets.get_mut(&interest.key) {
                watches.remove(&id);
                if watches.is_empty() {
                    targets.remove(&interest.key);
                }
            }
            if targets.is_empty() {
                self.kinds.remove(interest.kind);
            }
        }
    }

    pub fn matching(&self, kind: &str, key: &Key) -> impl Iterator<Item = &usize> {
        self.kinds.get(kind).into_iter().flat_map(move |targets| {
            targets
                .get(&None)
                .into_iter()
                .chain(targets.get(&Some(key.clone())))
                .flatten()
        })
    }
}
