//! A replica of protocol records: the records of a selection, as the
//! changes of each machine's log leave them. A daemon's view, each
//! subscription and a client's cache apply changes through it.
use std::collections::BTreeMap;

use imbl::OrdMap;
use shoal_ids::member_ids::MemberId;

use super::changes::{Change, Changes, Member};
use super::records::RecordKey;
use crate::change_log::Sequence;

pub trait Selection {
    fn selects(&self, member: &Member) -> bool;
}

pub struct Every;

impl Selection for Every {
    fn selects(&self, _: &Member) -> bool {
        true
    }
}

/// The records within a selection, never assumed to be all of a machine's
/// records, with the last batch applied of each machine. A clone shares
/// what neither changes.
#[derive(Debug, Clone, Default)]
pub struct Replica {
    records: OrdMap<RecordKey, Held>,
    cursors: OrdMap<Option<MemberId>, Sequence>,
}

#[derive(Debug, Clone)]
struct Held {
    machine: Option<MemberId>,
    member: Member,
}

impl Replica {
    pub fn get(&self, key: &RecordKey) -> Option<&Member> {
        self.records.get(key).map(|held| &held.member)
    }

    pub fn members(&self) -> impl Iterator<Item = &Member> {
        self.records.values().map(|held| &held.member)
    }

    /// The first key whose record `other` lacks, holds otherwise or holds
    /// where this replica lacks it.
    pub fn differing(&self, other: &Self) -> Option<RecordKey> {
        let held = (self.records.iter())
            .find(|(key, held)| (other.get(key)).is_none_or(|member| !same(&held.member, member)));
        let held = held.map(|(key, _)| key.clone());
        held.or_else(|| {
            (other.records.keys())
                .find(|key| !self.records.contains_key(*key))
                .cloned()
        })
    }

    pub fn cursor(&self, machine: Option<&MemberId>) -> Option<Sequence> {
        self.cursors.get(&machine.cloned()).copied()
    }

    /// Apply `changes` within `selection`, and return what they changed of
    /// the replica: each record put that it lacked or held otherwise, and
    /// the removal of each it held that is removed or leaves the
    /// selection. A record that leaves the selection is dropped, not
    /// removed at its machine.
    pub fn apply(&mut self, changes: &Changes, selection: &impl Selection) -> Vec<Change> {
        let applied = (changes.changes.iter())
            .filter_map(|change| self.change(changes.machine.as_ref(), change, selection))
            .collect();
        self.cursors
            .insert(changes.machine.clone(), changes.sequence);
        applied
    }

    /// Replace the records of `machine` within `selection` with those of
    /// `members` it selects, as a snapshot or a resync at `sequence` gives
    /// them, and return what that changed. Records of other machines stay.
    pub fn replace(
        &mut self,
        machine: Option<&MemberId>,
        sequence: Sequence,
        members: impl IntoIterator<Item = Member>,
        selection: &impl Selection,
    ) -> Vec<Change> {
        let mut kept: BTreeMap<RecordKey, Member> = (members.into_iter())
            .filter(|member| selection.selects(member))
            .map(|member| (member.record.key(), member))
            .collect();
        let gone: Vec<RecordKey> = (self.records.iter())
            .filter(|(key, held)| held.machine.as_ref() == machine && !kept.contains_key(*key))
            .map(|(key, _)| key.clone())
            .collect();
        let mut applied: Vec<Change> = (gone.into_iter())
            .filter_map(|key| self.drop_held(&key))
            .collect();
        for (_, member) in std::mem::take(&mut kept) {
            applied.extend(self.hold(machine, member));
        }
        self.cursors.insert(machine.cloned(), sequence);
        applied
    }

    fn change(
        &mut self,
        machine: Option<&MemberId>,
        change: &Change,
        selection: &impl Selection,
    ) -> Option<Change> {
        match change {
            Change::Put(member) if selection.selects(member) => {
                self.hold(machine, Member::clone(member))
            }
            Change::Put(member) => self.drop_held(&member.record.key()),
            Change::Remove(key) => self.drop_held(key),
        }
    }

    fn hold(&mut self, machine: Option<&MemberId>, member: Member) -> Option<Change> {
        let key = member.record.key();
        if (self.records.get(&key)).is_some_and(|held| same(&held.member, &member)) {
            return None;
        }
        let held = Held {
            machine: machine.cloned(),
            member: member.clone(),
        };
        self.records.insert(key, held);
        Some(Change::Put(Box::new(member)))
    }

    fn drop_held(&mut self, key: &RecordKey) -> Option<Change> {
        self.records.remove(key)?;
        Some(Change::Remove(key.clone()))
    }
}

fn same(a: &Member, b: &Member) -> bool {
    a.spaces == b.spaces
        && serde_json::to_value(&a.record).ok() == serde_json::to_value(&b.record).ok()
}

#[cfg(test)]
mod tests;
