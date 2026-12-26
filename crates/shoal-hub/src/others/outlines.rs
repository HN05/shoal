use std::collections::BTreeMap;

use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    model::Space,
    subscriptions::{
        records::{Record, RecordKey, RecordKind},
        replica::{CopyKey, Replica},
    },
};
use shoal_store::{
    Key, State, Write,
    kinds::{Index, OnRemove, Reference},
};

use super::records::OtherSourceKind;
use crate::space_outlines::{SpaceOutline, StoredOutline, outline_key};

shoal_store::stored_record! {
    /// The outline of another machine's space, beside its stored record.
    pub(crate) OtherOutlineKind(StoredOutline) kind hub_other_outlines {
        const REFERENCES: &'static [Reference<StoredOutline>] = &[Reference::kind::<OtherSourceKind>(
            "machine",
            |outline| Some(Key::new(outline.machine.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredOutline>] = &[OUTLINES_OF];

        fn key(outline: &StoredOutline) -> Key {
            outline.key()
        }
    }
    schema = crate::SCHEMA;
    writer = OutlineWriter;
    samples = crate::space_outlines::tests::outlines();
}

const OUTLINES_OF: Index<StoredOutline> = Index {
    name: "by_machine",
    key: |outline| Some(Key::new(outline.machine.as_str())),
};

/// The outline of each space of `machine` that `replica` holds, but the
/// hidden ones, which lists leave out.
fn drawn(replica: &Replica, machine: &MemberId) -> BTreeMap<SpaceId, SpaceOutline> {
    let repository = |space: &Space| {
        let key = RecordKey {
            kind: RecordKind::Repository,
            id: space.repository.as_ref()?.id.to_string(),
        };
        match &replica.get(&CopyKey::new(Some(machine), key))?.record {
            Record::Repository(repository) => Some(repository),
            _ => None,
        }
    };
    (replica.members_of(Some(machine)))
        .filter_map(|member| match &member.record {
            Record::Space(record) if !record.space.hidden => Some(&record.space),
            _ => None,
        })
        .map(|space| (space.id.clone(), SpaceOutline::of(space, repository(space))))
        .collect()
}

/// What brings the stored outlines of some machines to their records.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Redrawn {
    pub(super) put: Vec<StoredOutline>,
    pub(super) gone: Vec<(MemberId, SpaceId)>,
}

impl Redrawn {
    /// Add what brings the outlines of `machine` at `state` to the records
    /// that `replica` holds of it.
    pub(super) fn redraw(&mut self, state: &State, machine: &MemberId, replica: &Replica) {
        let mut drawn = drawn(replica, machine);
        for stored in of(state, machine) {
            match drawn.get(&stored.space.id) {
                Some(outline) if *outline == stored.space => {
                    drawn.remove(&stored.space.id);
                }
                Some(_) => {}
                None => (self.gone).push((machine.clone(), stored.space.id.clone())),
            }
        }
        (self.put).extend(drawn.into_values().map(|space| StoredOutline {
            machine: machine.clone(),
            space,
        }));
    }

    pub(super) fn write(self, tx: &Write<'_>) {
        for (machine, space) in &self.gone {
            tx.remove(&OutlineWriter::new(), &outline_key(machine, space));
        }
        for outline in self.put {
            tx.put(&OutlineWriter::new(), outline);
        }
    }
}

pub(super) fn of<'a>(
    state: &'a State,
    machine: &MemberId,
) -> impl Iterator<Item = &'a StoredOutline> {
    state.find::<OtherOutlineKind>(&OUTLINES_OF, &Key::new(machine.as_str()))
}

#[cfg(test)]
mod tests;
