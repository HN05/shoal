//! Live state: the records of every kind the store holds, with the
//! indexes their kinds declare, as persistent maps that a write overlays
//! and the store publishes whole. `docs/design/daemon.md`, under Live
//! state, describes it.
use std::fmt;

use imbl::{OrdMap, OrdSet};

use crate::kinds::{Index, Key, Keys, Kind, KindInfo, Stored, typed};
use crate::log::Sequence;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod checks;
pub(crate) mod load;

/// The records of every kind, as of the log's entry [`State::sequence`].
/// Cloning it is cheap: clones share what neither changes.
#[derive(Clone)]
pub struct State {
    sequence: Sequence,
    kinds: OrdMap<&'static str, Records>,
}

impl State {
    /// A state holding only the built-in records of `kinds`, before the
    /// log's first entry.
    pub(crate) fn empty(kinds: &[&'static dyn KindInfo]) -> Self {
        let kinds = (kinds.iter())
            .map(|info| (info.name(), Records::empty(*info)))
            .collect();
        Self {
            sequence: Sequence::START,
            kinds,
        }
    }

    /// The log's last entry this state holds the changes of.
    pub fn sequence(&self) -> Sequence {
        self.sequence
    }

    pub(crate) fn at(self, sequence: Sequence) -> Self {
        Self { sequence, ..self }
    }

    /// The record of `K` under `key`.
    pub fn get<K: Kind>(&self, key: &Key) -> Option<&K::Record> {
        let records = self.kinds.get(K::NAME)?;
        records.records.get(key).map(typed::<K>)
    }

    /// Every record of `K`, by key, from either end.
    pub fn all<K: Kind>(&self) -> impl DoubleEndedIterator<Item = &K::Record> + use<'_, K> {
        let records = self.kinds.get(K::NAME).map(|records| &records.records);
        (records.into_iter())
            .flat_map(|records| records.values())
            .map(typed::<K>)
    }

    /// The records of `K` that `index`, one of its unique or other indexes,
    /// maps to `value`, by key.
    pub fn find<K: Kind>(
        &self,
        index: &Index<K::Record>,
        value: &Key,
    ) -> impl Iterator<Item = &K::Record> + use<'_, K> {
        let records = self.kinds.get(K::NAME);
        let keys = records
            .map(|records| records.indexed(index.name, value))
            .unwrap_or_default();
        (keys.into_iter())
            .filter_map(move |key| records?.records.get(&key))
            .map(typed::<K>)
    }

    /// Every record, as its kind, its key and its JSON, by kind and key.
    pub fn dump(&self) -> anyhow::Result<Vec<(&'static str, &Key, serde_json::Value)>> {
        let mut dumped = Vec::new();
        for records in self.kinds.values() {
            for (key, record) in records.iter() {
                dumped.push((records.info.name(), key, records.info.json(record)?));
            }
        }
        Ok(dumped)
    }

    /// The kinds this state holds, by name.
    pub(crate) fn kinds(&self) -> impl Iterator<Item = &Records> {
        self.kinds.values()
    }

    pub(crate) fn kind(&self, name: &str) -> Option<&Records> {
        self.kinds.get(name)
    }

    /// The records of the kind `info`, which a write adds when its state
    /// lacks the kind.
    pub(crate) fn kind_mut(&mut self, info: &'static dyn KindInfo) -> &mut Records {
        (self.kinds.entry(info.name())).or_insert_with(|| Records::empty(info))
    }
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counts: Vec<_> = (self.kinds.iter())
            .map(|(name, records)| (name, records.records.len()))
            .collect();
        (f.debug_struct("State"))
            .field("sequence", &self.sequence)
            .field("records", &counts)
            .finish()
    }
}

/// An index as live state keeps it: each key it maps a record to, with
/// that record's key.
pub(crate) type Indexed = OrdSet<(Key, Key)>;

/// The records of one kind, with the indexes it declares.
#[derive(Clone)]
pub(crate) struct Records {
    pub info: &'static dyn KindInfo,
    records: OrdMap<Key, Stored>,
    /// Its unique indexes, then its other indexes, by name.
    indexes: OrdMap<&'static str, Indexed>,
    /// For each of its references, the records each target key has
    /// referring to it.
    references: Vec<Indexed>,
}

impl Records {
    /// The records of `info` before the log's first entry: its built-in
    /// ones.
    fn empty(info: &'static dyn KindInfo) -> Self {
        let (unique, others) = info.index_names();
        let indexes = (unique.into_iter().chain(others))
            .map(|name| (name, Indexed::new()))
            .collect();
        let mut records = Self {
            info,
            records: OrdMap::new(),
            indexes,
            references: vec![Indexed::new(); info.referring().len()],
        };
        for record in info.built_in() {
            records.insert(record);
        }
        records
    }

    pub fn get(&self, key: &Key) -> Option<&Stored> {
        self.records.get(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Key, &Stored)> {
        self.records.iter()
    }

    /// Put `record` under its key, and return the record it replaces.
    pub fn insert(&mut self, record: Stored) -> Option<Stored> {
        let key = self.info.key(&record);
        let old = self.remove(&key);
        let keys = self.info.keys(&record);
        self.index(&key, &keys, Indexed::insert);
        self.records.insert(key, record);
        old
    }

    /// Remove the record under `key`, and return it.
    pub fn remove(&mut self, key: &Key) -> Option<Stored> {
        let old = self.records.remove(key)?;
        let keys = self.info.keys(&old);
        self.index(key, &keys, |index, entry| index.remove(&entry));
        Some(old)
    }

    /// The keys of the records that the index `name` maps to `value`.
    pub fn indexed(&self, name: &str, value: &Key) -> Vec<Key> {
        let Some(index) = self.indexes.get(name) else {
            return Vec::new();
        };
        holders(index, value)
    }

    /// The keys of the records whose reference `at` names `target`.
    pub fn referring_to(&self, at: usize, target: &Key) -> Vec<Key> {
        holders(&self.references[at], target)
    }

    /// Add the record `key`, whose index keys are `keys`, to each index,
    /// or take it out, as `change` does to one.
    fn index<T>(&mut self, key: &Key, keys: &Keys, change: impl Fn(&mut Indexed, (Key, Key)) -> T) {
        let (unique, others) = self.info.index_names();
        let named = unique.into_iter().chain(others);
        let values = keys.unique.iter().chain(&keys.indexes);
        for (name, value) in named.zip(values) {
            if let (Some(index), Some(value)) = (self.indexes.get_mut(name), value) {
                change(index, (value.clone(), key.clone()));
            }
        }
        for (index, value) in self.references.iter_mut().zip(&keys.references) {
            if let Some(value) = value {
                change(index, (value.clone(), key.clone()));
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    /// These records with every index built from scratch, which a test
    /// compares with the indexes kept up to date.
    pub fn rebuilt(&self) -> Self {
        let mut rebuilt = Self::empty(self.info);
        for record in self.records.values() {
            rebuilt.insert(record.clone());
        }
        rebuilt
    }

    #[cfg(any(test, feature = "test-support"))]
    /// The first index whose entries differ from `other`'s, by name.
    pub fn index_differing(&self, other: &Self) -> Option<String> {
        let named =
            (self.indexes.iter()).find(|(name, index)| other.indexes.get(*name) != Some(index));
        if let Some((name, _)) = named {
            return Some((*name).to_owned());
        }
        let referring = self.info.referring();
        let at = (self.references.iter().zip(&other.references)).position(|(a, b)| a != b)?;
        Some(referring[at].name.to_owned())
    }
}

/// The record keys `index` holds beside `value`.
fn holders(index: &Indexed, value: &Key) -> Vec<Key> {
    let from = (value.clone(), Key::new(""));
    (index.range(from..))
        .take_while(|(held, _)| held == value)
        .map(|(_, key)| key.clone())
        .collect()
}

#[cfg(test)]
mod tests;
