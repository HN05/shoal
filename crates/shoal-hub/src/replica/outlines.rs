//! The outlines of the spaces that the hub's rows hold, which it falls back
//! to for the rows another release wrote.
use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    model::{Repository, Space},
    subscriptions::{
        changes::Change,
        records::{Record, RecordKind},
    },
};
use shoal_store::{
    Key, State, Write,
    kinds::{Index, OnRemove, Reference},
};

use super::rows::{self, ReplicaSourceKind, StoredRow};
use crate::{
    kept_messages,
    space_outlines::{SpaceOutline, StoredOutline, outline_key},
    time::UnixTime,
};

shoal_store::stored_record! {
    /// The outline of a machine's space, beside its row.
    pub(crate) ReplicaOutlineKind(StoredOutline) kind hub_replica_outlines {
        const REFERENCES: &'static [Reference<StoredOutline>] = &[Reference::kind::<ReplicaSourceKind>(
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

/// What the hub still knows of a machine whose rows another release wrote.
#[derive(Debug, PartialEq)]
pub(crate) struct Outlined {
    pub(crate) machine: MemberId,
    pub(crate) last_current: UnixTime,
    pub(crate) spaces: Vec<SpaceOutline>,
}

/// Every machine whose rows this release cannot read.
pub(crate) fn unreadable(state: &State) -> impl Iterator<Item = Outlined> {
    (state.all::<ReplicaSourceKind>())
        .filter(|source| !source.readable())
        .filter_map(|source| {
            Some(Outlined {
                machine: source.machine.clone(),
                last_current: source.current_at?,
                spaces: of(state, &source.machine)
                    .map(|stored| stored.space.clone())
                    .collect(),
            })
        })
}

fn of<'a>(state: &'a State, machine: &MemberId) -> impl Iterator<Item = &'a StoredOutline> {
    state.find::<ReplicaOutlineKind>(&OUTLINES_OF, &Key::new(machine.as_str()))
}

/// Bring the outlines of `machine` to its rows, of which `changed` were just
/// stored. A repository's change may alter the outline of any space. A row
/// this release cannot read keeps the outline it has.
pub(super) fn redraw(tx: &Write<'_>, machine: &MemberId, changed: &[StoredRow]) {
    let state = tx.state();
    let spaces: Vec<&StoredRow> = if changed.iter().any(|row| holds(row, RecordKind::Repository)) {
        (rows::of(&state, machine))
            .filter(|row| holds(row, RecordKind::Space))
            .collect()
    } else {
        (changed.iter())
            .filter(|row| holds(row, RecordKind::Space))
            .collect()
    };
    for row in spaces {
        let key = outline_key(machine, &SpaceId::from(row.id.as_str()));
        let stored = state.get::<ReplicaOutlineKind>(&key);
        let Ok(drawn) = drawn(&state, row) else {
            continue;
        };
        match drawn {
            Some(space) if stored.is_none_or(|stored| stored.space != space) => {
                let machine = machine.clone();
                tx.put(&OutlineWriter::new(), StoredOutline { machine, space });
            }
            None if stored.is_some() => {
                tx.remove(&OutlineWriter::new(), &key);
            }
            _ => {}
        }
    }
}

fn holds(row: &StoredRow, kind: RecordKind) -> bool {
    row.kind == kind.as_str()
}

/// The outline of the space `row` holds, but of a removed one or a hidden
/// one, which lists leave out.
fn drawn(state: &State, row: &StoredRow) -> Result<Option<SpaceOutline>> {
    let Some(Record::Space(record)) = record(row)? else {
        return Ok(None);
    };
    if record.space.hidden {
        return Ok(None);
    }
    let repository = repository(state, &row.machine, &record.space)?;
    Ok(Some(SpaceOutline::of(&record.space, repository.as_ref())))
}

fn repository(state: &State, machine: &MemberId, space: &Space) -> Result<Option<Repository>> {
    let Some(repository) = &space.repository else {
        return Ok(None);
    };
    let kind = RecordKind::Repository.as_str();
    let Some(row) = rows::row(state, machine, kind, repository.id.as_ref()) else {
        return Ok(None);
    };
    Ok(match record(row)? {
        Some(Record::Repository(repository)) => Some(repository),
        _ => None,
    })
}

/// The record `row` holds, unless it holds a removal.
fn record(row: &StoredRow) -> Result<Option<Record>> {
    Ok(match kept_messages::take(&row.change)? {
        Change::Put(member) if !row.removed() => Some(member.record),
        _ => None,
    })
}

#[cfg(test)]
mod tests;
