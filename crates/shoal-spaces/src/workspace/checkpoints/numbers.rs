//! Each workspace's last checkpoint number, which outlives its checkpoints
//! and the workspace, so a number never names a second one.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// A workspace's checkpoint numbering, which stays once the workspace
    /// goes, so a restore numbers on from it.
    pub(crate) NumberingKind(Numbering) kind checkpoint_numbers {
        fn key(numbering: &Numbering) -> Key {
            Key::new(numbering.workspace_id.as_str())
        }

        fn space(numbering: &Numbering) -> Option<SpaceId> {
            Some(numbering.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = NumberingWriter;
    samples = tests::numberings();
}

/// A workspace's numbering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Numbering {
    workspace_id: SpaceId,
    /// The number of the workspace's latest checkpoint.
    last: CheckpointNumber,
}

/// The number after `last`, the first when there is none.
fn after(last: Option<CheckpointNumber>) -> CheckpointNumber {
    CheckpointNumber::new(last.map_or(1, |last| last.get() + 1))
}

/// Take the next checkpoint number of the workspace `id`.
pub(super) fn take(tx: &Write<'_>, id: &SpaceId) -> CheckpointNumber {
    let last = after(last(&tx.state(), id));
    set(tx, id, last);
    last
}

/// Give the workspace `to` the numbering of `from`, keeping the later of
/// their last numbers, and forget `from`'s.
pub(super) fn reassign(tx: &Write<'_>, from: &SpaceId, to: &SpaceId) {
    let state = tx.state();
    let Some(moved) = last(&state, from) else {
        return;
    };
    let kept = last(&state, to).map_or(moved, |kept| kept.max(moved));
    set(tx, to, kept);
    tx.remove(&NumberingWriter::new(), &Key::new(from.as_str()));
}

/// Forget the numbering of each workspace that `kept` does not keep.
pub(super) fn forget_unless(tx: &Write<'_>, kept: impl Fn(&SpaceId) -> Result<bool>) -> Result<()> {
    for numbering in tx.state().all::<NumberingKind>() {
        if !kept(&numbering.workspace_id)? {
            tx.remove(
                &NumberingWriter::new(),
                &Key::new(numbering.workspace_id.as_str()),
            );
        }
    }
    Ok(())
}

fn last(state: &State, id: &SpaceId) -> Option<CheckpointNumber> {
    let numbering = state.get::<NumberingKind>(&Key::new(id.as_str()))?;
    Some(numbering.last)
}

fn set(tx: &Write<'_>, id: &SpaceId, last: CheckpointNumber) {
    let workspace_id = id.clone();
    tx.put(&NumberingWriter::new(), Numbering { workspace_id, last });
}

#[cfg(test)]
mod tests;
