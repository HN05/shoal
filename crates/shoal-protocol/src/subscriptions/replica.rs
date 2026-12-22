//! A replica of protocol records: the records of a selection, as the
//! changes of each machine's log leave them. A daemon's view, each
//! subscription and a client's cache apply changes through it.
use std::collections::BTreeSet;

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

/// What names one machine's copy of a record in a replica. Machines may
/// each hold a record under the same key, such as a thread with parties
/// on both, and a change from one never touches another's copy.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CopyKey {
    /// The machine whose log made the copy; none for a machine in no hub.
    pub machine: Option<MemberId>,
    pub record: RecordKey,
}

impl CopyKey {
    pub fn new(machine: Option<&MemberId>, record: RecordKey) -> Self {
        Self {
            machine: machine.cloned(),
            record,
        }
    }
}

/// The records within a selection, never assumed to be all of a machine's
/// records, with the last batch applied of each machine. A clone shares
/// what neither changes.
#[derive(Debug, Clone, Default)]
pub struct Replica {
    records: OrdMap<CopyKey, Member>,
    cursors: OrdMap<Option<MemberId>, Sequence>,
}

impl Replica {
    pub fn get(&self, key: &CopyKey) -> Option<&Member> {
        self.records.get(key)
    }

    /// Every machine's copy of every record.
    pub fn members(&self) -> impl Iterator<Item = &Member> {
        self.records.values()
    }

    pub fn copies(&self) -> impl Iterator<Item = (&CopyKey, &Member)> {
        self.records.iter()
    }

    /// The copies `machine` made.
    pub fn members_of<'a>(
        &'a self,
        machine: Option<&'a MemberId>,
    ) -> impl Iterator<Item = &'a Member> + 'a {
        (self.records.iter())
            .filter(move |(key, _)| key.machine.as_ref() == machine)
            .map(|(_, member)| member)
    }

    /// The first copy that `other` lacks, holds otherwise or holds where
    /// this replica lacks it.
    pub fn differing(&self, other: &Self) -> Option<CopyKey> {
        let held = (self.records.iter())
            .find(|(key, held)| (other.get(key)).is_none_or(|member| !same(held, member)));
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
    /// the replica's copies of their machine: each record put that it
    /// lacked or held otherwise, and the removal of each it held that is
    /// removed or leaves the selection. A record that leaves the selection
    /// is dropped, not removed at its machine.
    pub fn apply(&mut self, changes: &Changes, selection: &impl Selection) -> Vec<Change> {
        let machine = changes.machine.as_ref();
        let applied = (changes.changes.iter())
            .filter_map(|change| self.change(machine, change, selection))
            .collect();
        self.cursors.insert(machine.cloned(), changes.sequence);
        applied
    }

    /// Replace the copies of `machine` within `selection` with those of
    /// `members` it selects, as a snapshot or a resync at `sequence` gives
    /// them, and return what that changed. Other machines' copies stay,
    /// whatever their keys.
    pub fn replace(
        &mut self,
        machine: Option<&MemberId>,
        sequence: Sequence,
        members: impl IntoIterator<Item = Member>,
        selection: &impl Selection,
    ) -> Vec<Change> {
        let kept: Vec<Member> = (members.into_iter())
            .filter(|member| selection.selects(member))
            .collect();
        let kept_keys: BTreeSet<RecordKey> =
            kept.iter().map(|member| member.record.key()).collect();
        let gone: Vec<RecordKey> = (self.records.keys())
            .filter(|key| key.machine.as_ref() == machine && !kept_keys.contains(&key.record))
            .map(|key| key.record.clone())
            .collect();
        let mut applied: Vec<Change> = (gone.into_iter())
            .filter_map(|key| self.drop_held(machine, key))
            .collect();
        for member in kept {
            applied.extend(self.hold(machine, member));
        }
        self.cursors.insert(machine.cloned(), sequence);
        applied
    }

    /// Bring the copies within `selection` to those `source` holds, machine
    /// by machine, as a replica that fell behind `source` does, and return
    /// what that changed of each machine's copies. A machine that `source`
    /// lacks loses its copies and its cursor.
    pub fn resync(&mut self, source: &Self, selection: &impl Selection) -> Vec<Changes> {
        let machines: BTreeSet<Option<MemberId>> = (self.cursors.keys())
            .chain(source.cursors.keys())
            .cloned()
            .collect();
        (machines.into_iter())
            .map(|machine| {
                let sequence = source.cursor(machine.as_ref());
                let members = source.members_of(machine.as_ref()).cloned();
                let at = sequence.unwrap_or(Sequence::START);
                let changes = self.replace(machine.as_ref(), at, members, selection);
                if sequence.is_none() {
                    self.cursors.remove(&machine);
                }
                Changes {
                    machine,
                    sequence: at,
                    changes,
                }
            })
            .collect()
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
            Change::Put(member) => self.drop_held(machine, member.record.key()),
            Change::Remove(key) => self.drop_held(machine, key.clone()),
        }
    }

    fn hold(&mut self, machine: Option<&MemberId>, member: Member) -> Option<Change> {
        let key = CopyKey::new(machine, member.record.key());
        if (self.records.get(&key)).is_some_and(|held| same(held, &member)) {
            return None;
        }
        self.records.insert(key, member.clone());
        Some(Change::Put(Box::new(member)))
    }

    fn drop_held(&mut self, machine: Option<&MemberId>, key: RecordKey) -> Option<Change> {
        self.records.remove(&CopyKey::new(machine, key.clone()))?;
        Some(Change::Remove(key))
    }
}

fn same(a: &Member, b: &Member) -> bool {
    a.spaces == b.spaces
        && serde_json::to_value(&a.record).ok() == serde_json::to_value(&b.record).ok()
}

mod merged;

pub use merged::MachineCopy;

#[cfg(test)]
mod tests;
