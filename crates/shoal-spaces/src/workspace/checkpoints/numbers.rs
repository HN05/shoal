//! The numbering outlives the checkpoints and the worktree, so a number never
//! names a second one.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    pub(crate) NumberingKind(Numbering) kind checkpoint_numbers {
        fn key(numbering: &Numbering) -> Key {
            Key::new(numbering.worktree_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = NumberingWriter;
    samples = tests::numberings();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Numbering {
    worktree_id: WorktreeId,
    last: CheckpointNumber,
}

fn after(last: Option<CheckpointNumber>) -> CheckpointNumber {
    CheckpointNumber::new(last.map_or(1, |last| last.get() + 1))
}

pub(super) fn take(tx: &Write<'_>, id: &WorktreeId) -> CheckpointNumber {
    let last = after(last(&tx.state(), id));
    set(tx, id, last);
    last
}

pub(super) fn forget_unless(
    tx: &Write<'_>,
    kept: impl Fn(&WorktreeId) -> Result<bool>,
) -> Result<()> {
    for numbering in tx.state().all::<NumberingKind>() {
        if !kept(&numbering.worktree_id)? {
            tx.remove(
                &NumberingWriter::new(),
                &Key::new(numbering.worktree_id.as_str()),
            );
        }
    }
    Ok(())
}

fn last(state: &State, id: &WorktreeId) -> Option<CheckpointNumber> {
    let numbering = state.get::<NumberingKind>(&Key::new(id.as_str()))?;
    Some(numbering.last)
}

fn set(tx: &Write<'_>, id: &WorktreeId, last: CheckpointNumber) {
    let worktree_id = id.clone();
    tx.put(&NumberingWriter::new(), Numbering { worktree_id, last });
}

#[cfg(test)]
mod tests;
