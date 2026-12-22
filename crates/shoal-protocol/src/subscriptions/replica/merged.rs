//! How a listing shows records that several machines' copies make: each
//! record once.
use std::collections::{BTreeMap, btree_map::Entry};

use shoal_ids::member_ids::MemberId;

use super::{CopyKey, Replica};
use crate::item_numbers::ItemNumber;
use crate::model::Repository;
use crate::repository::by_origin::{Grouped, by_origin};
use crate::subscriptions::records::{Record, RecordKey, RecordKind};
use crate::threads::Thread;

/// A machine's copy of a record.
pub type MachineCopy<'a, T> = (Option<&'a MemberId>, &'a T);

impl Replica {
    /// Each thread once, by its canonical number: the copy of the machine
    /// that holds the space it was opened in, else the copy of the lowest
    /// machine ID.
    pub fn threads(&self) -> Vec<&Thread> {
        let mut merged: BTreeMap<ItemNumber, MachineCopy<'_, Thread>> = BTreeMap::new();
        for (key, thread) in self.copies_of_kind(RecordKind::Thread, thread_of) {
            let copy = (key.machine.as_ref(), thread);
            match merged.entry(thread.canonical()) {
                Entry::Vacant(entry) => {
                    entry.insert(copy);
                }
                Entry::Occupied(mut entry) => {
                    if !self.keeps_thread(*entry.get()) && self.keeps_thread(copy) {
                        entry.insert(copy);
                    }
                }
            }
        }
        merged.into_values().map(|(_, thread)| thread).collect()
    }

    /// Each repository once, as `by_origin` matches them: the copies of
    /// `here`, each with the other machines' copies of its origin, then
    /// those other machines' copies that match none of `here`'s.
    /// `origin` gives a copy's origin key; a copy without one matches no
    /// other.
    pub fn repositories_by_origin<'a, K: PartialEq>(
        &'a self,
        here: Option<&MemberId>,
        origin: impl Fn(MachineCopy<'a, Repository>) -> Option<K>,
    ) -> Vec<Grouped<&'a Repository, MachineCopy<'a, Repository>>> {
        let copies = self.copies_of_kind(RecordKind::Repository, repository_of);
        let (local, elsewhere): (Vec<_>, Vec<_>) = copies
            .map(|(key, repository)| (key.machine.as_ref(), repository))
            .partition(|(machine, _)| *machine == here);
        let local = (local.into_iter()).map(|copy| (copy.1, origin(copy)));
        let elsewhere = (elsewhere.into_iter()).map(|copy| (copy, origin(copy)));
        by_origin(local, elsewhere)
    }

    fn copies_of_kind<'a, T: 'a>(
        &'a self,
        kind: RecordKind,
        of: impl Fn(&'a Record) -> Option<&'a T> + 'a,
    ) -> impl Iterator<Item = (&'a CopyKey, &'a T)> + 'a {
        (self.copies())
            .filter(move |(key, _)| key.record.kind == kind)
            .filter_map(move |(key, member)| Some((key, of(&member.record)?)))
    }

    /// Whether the copy's machine holds the space the thread was opened
    /// in.
    fn keeps_thread(&self, (machine, thread): MachineCopy<'_, Thread>) -> bool {
        let space = RecordKey {
            kind: RecordKind::Space,
            id: thread.space_id.to_string(),
        };
        self.get(&CopyKey::new(machine, space)).is_some()
    }
}

fn thread_of(record: &Record) -> Option<&Thread> {
    match record {
        Record::Thread(thread) => Some(thread.as_ref()),
        _ => None,
    }
}

fn repository_of(record: &Record) -> Option<&Repository> {
    match record {
        Record::Repository(repository) => Some(repository),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
