//! The stored branch intent: the reserved branch a workspace is moving to.
use crate::Spaces;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use shoal_store::Write;

use crate::{git, model::Workspace};

/// The workspace's name stays.
pub(super) struct BranchIntent {
    pub branch: BranchName,
}

impl BranchIntent {
    /// Runs in the caller's transaction.
    pub(super) fn record(&self, db: &Write<'_>, workspace_id: &SpaceId) -> Result<()> {
        db.execute(
            "INSERT INTO workspace_renames(workspace_id,branch) VALUES (?1,?2)",
            params![workspace_id, self.branch],
        )?;
        Ok(())
    }
}

impl Spaces {
    pub(super) async fn branch_intent(
        &self,
        workspace_id: &SpaceId,
    ) -> Result<Option<BranchIntent>> {
        let id = workspace_id.to_owned();
        self.store
            .read(move |db| {
                Ok(db
                    .query_row(
                        "SELECT branch FROM workspace_renames WHERE workspace_id=?1",
                        [id],
                        |row| {
                            Ok(BranchIntent {
                                branch: row.get(0)?,
                            })
                        },
                    )
                    .optional()?)
            })
            .await
    }

    /// Moves dependent bases to the new branch and releases the reservation
    /// in the same transaction.
    pub(super) async fn commit_rename(
        &self,
        workspace: &Workspace,
        intent: BranchIntent,
    ) -> Result<()> {
        let id = workspace.id.clone();
        let repository_id = workspace.repository_id.clone();
        let old_base = git::local_ref(workspace.require_branch("renaming a branch")?);
        self.store
            .write(move |tx| {
                tx.execute(
                    "UPDATE workspaces SET branch=?2 WHERE id=?1",
                    params![id, intent.branch],
                )?;
                tx.execute(
                    "UPDATE workspaces SET base_ref=?3
                     WHERE id IN (SELECT id FROM spaces WHERE repository_id=?1) AND base_ref=?2",
                    params![repository_id, old_base, git::local_ref(&intent.branch)],
                )?;
                release(tx, &id)?;
                Ok(())
            })
            .await
    }

    /// Keeps the recorded head.
    pub(super) async fn cancel_branch_change(&self, workspace_id: &SpaceId) -> Result<()> {
        let id = workspace_id.to_owned();
        self.store.write(move |db| release(db, &id)).await
    }
}

fn release(db: &Write<'_>, workspace_id: &SpaceId) -> Result<()> {
    db.execute(
        "DELETE FROM workspace_renames WHERE workspace_id=?1",
        [workspace_id],
    )?;
    Ok(())
}
