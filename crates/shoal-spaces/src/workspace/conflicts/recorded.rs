//! The last check of each workspace against its default conflict target,
//! which merging reads instead of checking again.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::model::{ChangedOnBothSides, ConflictCheck};

shoal_store::stored_record! {
    /// A workspace's last check against its default conflict target, which
    /// goes with the workspace.
    pub(crate) CheckKind(StoredCheck) kind changed_on_both_sides {
        const REFERENCES: &'static [Reference<StoredCheck>] = &[Reference::table(
            "workspace",
            ("workspaces", "id"),
            |check| Some(Key::new(check.workspace_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(check: &StoredCheck) -> Key {
            Key::new(check.workspace_id.as_str())
        }

        fn space(check: &StoredCheck) -> Option<SpaceId> {
            Some(check.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = CheckWriter;
    samples = tests::checks();
}

/// A workspace's check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCheck {
    workspace_id: SpaceId,
    target: String,
    target_commit: CommitId,
    head: CommitId,
    /// The files changed on both sides, empty when the check found none.
    files: Vec<String>,
}

impl From<StoredCheck> for ChangedOnBothSides {
    fn from(stored: StoredCheck) -> Self {
        let StoredCheck {
            workspace_id: _,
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

/// Does nothing once the workspace is gone.
pub(super) fn save(db: &Write<'_>, check: &ConflictCheck) -> Result<()> {
    let stored = StoredCheck {
        workspace_id: check.workspace_id.clone(),
        target: check.target.clone(),
        target_commit: check.target_commit.clone(),
        head: check.head.clone(),
        files: check.changed_on_both_sides.clone(),
    };
    if shoal_store::exists(
        db,
        "SELECT 1 FROM workspaces WHERE id=?1",
        [&check.workspace_id],
    )? {
        db.put(&CheckWriter::new(), stored);
    }
    Ok(())
}

pub fn get(state: &State, workspace_id: &SpaceId) -> Option<ChangedOnBothSides> {
    let check = state.get::<CheckKind>(&Key::new(workspace_id.as_str()))?;
    Some(check.clone().into())
}

/// The checks that found files changed on both sides, by workspace ID.
pub fn listing_files(state: &State) -> Vec<(SpaceId, ChangedOnBothSides)> {
    let mut checks: Vec<_> = (state.all::<CheckKind>())
        .map(|check| (check.workspace_id.clone(), check.clone().into()))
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
