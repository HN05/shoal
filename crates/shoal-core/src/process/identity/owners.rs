//! Who owned the processes inventories attributed, by unique process ID, so
//! a process stays attributable once the ancestors that told have exited. A
//! process keeps its own unique ID for life, and one launchd adopted keeps its
//! exited parent's until it replaces its image; neither is ever reused within
//! a boot, which the daemon's memory never outlives.
use super::marks::Marks;
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, PoisonError},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Told {
    Owner(Marks),
    NoExecution,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Evidence {
    pub(super) told: Told,
    /// Read from the process's own environment, rather than inferred from an
    /// ancestor's, which a process that replaced its image may no longer
    /// share.
    pub(super) direct: bool,
}

/// What an inventory told of a process, which may yield to what an earlier
/// one told.
pub(super) trait Recalled: Clone {
    fn yields_to(&self, _earlier: &Self) -> bool {
        false
    }
}

impl Recalled for Evidence {
    /// An inference never replaces a reading of the process itself.
    fn yields_to(&self, earlier: &Self) -> bool {
        !self.direct && earlier.direct
    }
}

pub(super) struct Owners<T = Evidence>(Mutex<Memory<T>>);

impl<T> Default for Owners<T> {
    fn default() -> Self {
        Self(Mutex::new(Memory {
            entries: HashMap::new(),
            inventories: 0,
        }))
    }
}

struct Memory<T> {
    entries: HashMap<u64, Entry<T>>,
    inventories: u64,
}

struct Entry<T> {
    evidence: T,
    named: u64,
}

impl<T: Recalled> Owners<T> {
    pub(super) fn recall(&self, unique: u64) -> Option<T> {
        let memory = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        memory
            .entries
            .get(&unique)
            .map(|entry| entry.evidence.clone())
    }

    /// Record an inventory's evidence over what earlier ones told, unless it
    /// yields to that, and forget what
    /// neither it nor the inventory before it named, as no process in `live`
    /// names it as itself or its parent: a process that forked and exited
    /// between one inventory's listing and its reading leaves a child only the
    /// next inventory lists, and after that no process can name it again.
    pub(super) fn update(&self, evidence: Vec<(u64, T)>, live: &HashSet<u64>) {
        let mut memory = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        memory.inventories += 1;
        let now = memory.inventories;
        for unique in live {
            if let Some(entry) = memory.entries.get_mut(unique) {
                entry.named = now;
            }
        }
        memory.entries.retain(|_, entry| entry.named + 1 >= now);
        for (unique, evidence) in evidence {
            match memory.entries.get_mut(&unique) {
                Some(entry) if evidence.yields_to(&entry.evidence) => entry.named = now,
                Some(entry) => {
                    *entry = Entry {
                        evidence,
                        named: now,
                    }
                }
                None => {
                    memory.entries.insert(
                        unique,
                        Entry {
                            evidence,
                            named: now,
                        },
                    );
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        let memory = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        memory.entries.len()
    }
}
