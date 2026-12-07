//! What each pair's last check covered, kept for the workspace of this
//! machine it reports to.
use std::collections::HashMap;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// What a pair's last check covered, which goes with the workspace it
    /// reports to.
    pub(crate) PairKind(StoredCheck) kind conflicts_between_spaces {
        const REFERENCES: &'static [Reference<StoredCheck>] = &[Reference::table(
            "workspace",
            ("workspaces", "id"),
            |check| Some(Key::new(check.workspace_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(check: &StoredCheck) -> Key {
            key(&check.workspace_id, &check.other_id)
        }

        fn space(check: &StoredCheck) -> Option<SpaceId> {
            Some(check.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PairWriter;
    samples = tests::checks();
}

fn key(id: &SpaceId, other: &SpaceId) -> Key {
    Key::of(&[id.as_str(), other.as_str()])
}

/// A pair's check: the workspace that reports it, the other side, and
/// what the check covered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCheck {
    workspace_id: SpaceId,
    other_id: SpaceId,
    head: CommitId,
    other_head: CommitId,
    branch: BranchName,
    sensitive: String,
}

impl StoredCheck {
    fn of(id: &SpaceId, other: &SpaceId, check: &Check) -> Self {
        let Check {
            heads: (head, other_head),
            branch,
            sensitive,
        } = check.clone();
        Self {
            workspace_id: id.clone(),
            other_id: other.clone(),
            head,
            other_head,
            branch,
            sensitive,
        }
    }

    fn check(&self) -> Check {
        Check {
            heads: (self.head.clone(), self.other_head.clone()),
            branch: self.branch.clone(),
            sensitive: self.sensitive.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Check {
    pub(super) heads: (CommitId, CommitId),
    pub(super) branch: BranchName,
    pub(super) sensitive: String,
}

/// The last check of each pair, by its workspace and the other.
pub(super) type Covered = HashMap<(SpaceId, SpaceId), Check>;

/// The last check of each recorded pair.
pub(super) fn covered(state: &State) -> Covered {
    let checks = state.all::<PairKind>();
    let pair = |check: &StoredCheck| (check.workspace_id.clone(), check.other_id.clone());
    checks.map(|check| (pair(check), check.check())).collect()
}

/// Does nothing once the workspace is gone.
pub(super) fn save(db: &Write<'_>, id: &SpaceId, other: &SpaceId, check: &Check) -> Result<()> {
    if shoal_store::exists(db, "SELECT 1 FROM workspaces WHERE id=?1", [id])? {
        db.put(&PairWriter::new(), StoredCheck::of(id, other, check));
    }
    Ok(())
}

pub(super) fn forget(db: &Write<'_>, pairs: &[(SpaceId, SpaceId)]) {
    for (id, other) in pairs {
        db.remove(&PairWriter::new(), &key(id, other));
    }
}

#[cfg(test)]
mod tests;
