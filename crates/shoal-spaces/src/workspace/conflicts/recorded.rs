//! The last check of each worktree against its default conflict target,
//! which merging reads instead of checking again.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_refs::CommitId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::model::{ChangedOnBothSides, ConflictCheck};

shoal_store::stored_record! {
    /// A worktree's last check against its default conflict target, which
    /// goes with the worktree.
    pub(crate) CheckKind(StoredCheck) kind changed_on_both_sides {
        const REFERENCES: &'static [Reference<StoredCheck>] = &[Reference::kind::<shoal_store::workspace_records::WorkspaceKind>("worktree",
            |check| Some(Key::new(check.worktree_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(check: &StoredCheck) -> Key {
            Key::new(check.worktree_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = CheckWriter;
    samples = tests::checks();
}

/// A worktree's check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCheck {
    worktree_id: WorktreeId,
    target: String,
    target_commit: CommitId,
    head: CommitId,
    /// The files changed on both sides, empty when the check found none.
    files: Vec<String>,
}

impl From<StoredCheck> for ChangedOnBothSides {
    fn from(stored: StoredCheck) -> Self {
        let StoredCheck {
            worktree_id: _,
            target,
            target_commit,
            head,
            files,
        } = stored;
        Self {
            target,
            target_commit,
            head,
            files,
        }
    }
}

/// Recorded for the worktree the checked workspace works in. Does nothing
/// once that worktree is gone.
pub(super) fn save(db: &Write<'_>, check: &ConflictCheck) -> Result<()> {
    let state = db.state();
    let Some(worktree_id) = shoal_store::spaces::worktree_of(&state, &check.workspace_id) else {
        return Ok(());
    };
    let stored = StoredCheck {
        worktree_id,
        target: check.target.clone(),
        target_commit: check.target_commit.clone(),
        head: check.head.clone(),
        files: check.changed_on_both_sides.clone(),
    };
    db.put(&CheckWriter::new(), stored);
    Ok(())
}

pub fn get(state: &State, worktree_id: &WorktreeId) -> Option<ChangedOnBothSides> {
    let check = state.get::<CheckKind>(&Key::new(worktree_id.as_str()))?;
    Some(check.clone().into())
}

/// The checks that found files changed on both sides, by the ID of the
/// workspace working in each checked worktree.
pub fn listing_files(state: &State) -> Vec<(SpaceId, ChangedOnBothSides)> {
    let mut checks: Vec<_> = (state.all::<CheckKind>())
        .filter_map(|check| {
            let worktree = shoal_store::spaces::worktree_row(state, &check.worktree_id)?;
            let worker = shoal_store::spaces::worker(state, worktree)?;
            Some((worker.id.clone(), check.clone().into()))
        })
        .collect();
    checks.sort_by(|(a, _), (b, _)| a.cmp(b));
    finding_files(checks)
}

/// Of `checks`, those that found files changed on both sides.
fn finding_files(checks: Vec<(SpaceId, ChangedOnBothSides)>) -> Vec<(SpaceId, ChangedOnBothSides)> {
    (checks.into_iter())
        .filter(|(_, check)| !check.files.is_empty())
        .collect()
}

#[cfg(test)]
mod tests;
