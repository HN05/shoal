//! How the store keeps what blocks each queued entry: a record of each
//! blocker, numbered in the order it was recorded, which goes with its
//! entry.
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_store::agent_queue::AgentQueueKind;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write, kind_ids};

use crate::state::BlockerKind;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// What blocks a queued entry.
    pub(crate) BlockerRecordKind(StoredBlocker) kind agent_queue_blockers {
        const REFERENCES: &'static [Reference<StoredBlocker>] = &[ENTRY];
        const UNIQUE: &'static [Index<StoredBlocker>] = &[BY_ENTRY_TARGET];
        const INDEXES: &'static [Index<StoredBlocker>] = &[BY_ENTRY, BY_TARGET];

        fn key(blocker: &StoredBlocker) -> Key {
            blocker_key(&blocker.entry_id, blocker.number)
        }

        fn affects(state: &State, blocker: &StoredBlocker) -> Vec<Affected> {
            crate::queue::store::affected_by_entry(state, &blocker.entry_id)
        }
    }
    schema = crate::SCHEMA;
    writer = BlockerWriter;
    samples = tests::samples();
}

/// A blocker goes with its entry.
const ENTRY: Reference<StoredBlocker> = Reference::kind::<AgentQueueKind>(
    "entry",
    |blocker| Some(Key::new(blocker.entry_id.as_str())),
    OnRemove::Cascade,
);

/// An entry waits for each target once.
const BY_ENTRY_TARGET: Index<StoredBlocker> = Index {
    name: "by_entry_target",
    key: |blocker| {
        Some(entry_target_key(
            &blocker.entry_id,
            blocker.kind,
            &blocker.target,
        ))
    },
};

/// The blockers of each entry.
const BY_ENTRY: Index<StoredBlocker> = Index {
    name: "by_entry",
    key: |blocker| Some(Key::new(blocker.entry_id.as_str())),
};

/// The blockers that wait for each target.
const BY_TARGET: Index<StoredBlocker> = Index {
    name: "by_target",
    key: |blocker| Some(target_key(blocker.kind, &blocker.target)),
};

/// What blocks the entry `entry_id`, numbered from the kind's own sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredBlocker {
    pub entry_id: QueueEntryId,
    pub number: i64,
    pub kind: BlockerKind,
    pub target: String,
}

fn blocker_key(entry: &QueueEntryId, number: i64) -> Key {
    Key::of(&[entry.as_str(), &format!("{number:020}")])
}

fn entry_target_key(entry: &QueueEntryId, kind: BlockerKind, target: &str) -> Key {
    Key::of(&[entry.as_str(), kind.as_str(), target])
}

fn target_key(kind: BlockerKind, target: &str) -> Key {
    Key::of(&[kind.as_str(), target])
}

/// Record that `kind` and `target` block `entry`, unless they do already.
pub(crate) fn add(tx: &Write<'_>, entry: &QueueEntryId, kind: BlockerKind, target: &str) {
    let state = tx.state();
    let key = entry_target_key(entry, kind, target);
    if state
        .find::<BlockerRecordKind>(&BY_ENTRY_TARGET, &key)
        .next()
        .is_some()
    {
        return;
    }
    let writer = BlockerWriter::new();
    let blocker = StoredBlocker {
        entry_id: entry.clone(),
        number: kind_ids::next(tx, &writer),
        kind,
        target: target.to_owned(),
    };
    tx.put(&writer, blocker);
}

/// The blockers of `entry`, in the order they were recorded.
pub(crate) fn of_entry<'s>(state: &'s State, entry: &QueueEntryId) -> Vec<&'s StoredBlocker> {
    let mut blockers: Vec<_> =
        (state.find::<BlockerRecordKind>(&BY_ENTRY, &Key::new(entry.as_str()))).collect();
    blockers.sort_by_key(|blocker| blocker.number);
    blockers
}

/// Whether anything blocks `entry`.
pub(crate) fn blocked(state: &State, entry: &QueueEntryId) -> bool {
    let entry = Key::new(entry.as_str());
    state
        .find::<BlockerRecordKind>(&BY_ENTRY, &entry)
        .next()
        .is_some()
}

/// Whether anything besides its space's setup blocks `entry`.
pub(crate) fn held(state: &State, entry: &QueueEntryId) -> bool {
    let entry = Key::new(entry.as_str());
    (state.find::<BlockerRecordKind>(&BY_ENTRY, &entry))
        .any(|blocker| blocker.kind != BlockerKind::Setup)
}

/// Have the entry `to` wait for what `from` waits for, in its place.
pub(crate) fn move_entry(tx: &Write<'_>, from: &QueueEntryId, to: &QueueEntryId) {
    let state = tx.state();
    let writer = BlockerWriter::new();
    for blocker in of_entry(&state, from) {
        tx.remove(&writer, &blocker_key(from, blocker.number));
        let moved = StoredBlocker {
            entry_id: to.clone(),
            ..blocker.clone()
        };
        tx.put(&writer, moved);
    }
}

/// The blockers that wait for `kind` and `target`.
pub(crate) fn waiting_for<'s>(
    state: &'s State,
    kind: BlockerKind,
    target: &str,
) -> Vec<&'s StoredBlocker> {
    (state.find::<BlockerRecordKind>(&BY_TARGET, &target_key(kind, target))).collect()
}

/// Whether an entry waits for the setup of `workspace`.
pub(crate) fn setup_awaited(state: &State, workspace: &SpaceId) -> bool {
    !waiting_for(state, BlockerKind::Setup, workspace.as_str()).is_empty()
}

/// The workspaces whose setup an entry waits for.
pub(crate) fn awaited_setups(state: &State) -> BTreeSet<SpaceId> {
    (all(state).filter(|blocker| blocker.kind == BlockerKind::Setup))
        .map(|blocker| SpaceId::from(blocker.target.clone()))
        .collect()
}

/// Every blocker.
pub(crate) fn all(state: &State) -> impl Iterator<Item = &StoredBlocker> {
    state.all::<BlockerRecordKind>()
}

/// Forget the blockers that wait for `kind` and `target`.
pub(crate) fn forget(tx: &Write<'_>, kind: BlockerKind, target: &str) {
    let state = tx.state();
    for blocker in waiting_for(&state, kind, target) {
        remove(tx, blocker);
    }
}

pub(super) fn remove(tx: &Write<'_>, blocker: &StoredBlocker) {
    tx.remove(
        &BlockerWriter::new(),
        &blocker_key(&blocker.entry_id, blocker.number),
    );
}

/// Have `to` wait where `from` waited, for each entry that does not wait
/// for `to` already, and forget `from`.
pub(crate) fn replace(
    tx: &Write<'_>,
    (from_kind, from): (BlockerKind, &str),
    (to_kind, to): (BlockerKind, &str),
) {
    let state = tx.state();
    for blocker in waiting_for(&state, from_kind, from) {
        let writer = BlockerWriter::new();
        tx.remove(&writer, &blocker_key(&blocker.entry_id, blocker.number));
        let taken = entry_target_key(&blocker.entry_id, to_kind, to);
        if tx
            .state()
            .find::<BlockerRecordKind>(&BY_ENTRY_TARGET, &taken)
            .next()
            .is_none()
        {
            let replaced = StoredBlocker {
                kind: to_kind,
                target: to.to_owned(),
                ..blocker.clone()
            };
            tx.put(&writer, replaced);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
