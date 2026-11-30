//! The stored branch intent: the reserved branch a workspace is moving to.
use crate::Spaces;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use shoal_store::Write;

use crate::{
    git,
    model::{MadeFor, StartingCommit, Workspace},
};

shoal_states::states!(
    /// What a branch intent changes.
    ChangeKind {
        /// The workspace's branch takes another name.
        Rename => "rename",
        /// The workspace takes a new branch of its own.
        Create => "create",
        /// The workspace takes a new branch that pushes to the head of the
        /// fork PR it is at, which stays its work.
        PullHead => "pull_head",
    }
);

/// The workspace's name stays.
pub(super) struct BranchIntent {
    pub branch: BranchName,
    pub kind: ChangeKind,
}

impl BranchIntent {
    /// Runs in the caller's transaction.
    pub(super) fn record(&self, db: &Write<'_>, workspace_id: &SpaceId) -> Result<()> {
        db.execute(
            "INSERT INTO workspace_renames(workspace_id,branch,kind) VALUES (?1,?2,?3)",
            params![workspace_id, self.branch, self.kind],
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
                        "SELECT branch,kind FROM workspace_renames WHERE workspace_id=?1",
                        [id],
                        |row| {
                            Ok(BranchIntent {
                                branch: row.get(0)?,
                                kind: row.get(1)?,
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

    /// Records the workspace as on the new branch, building on the fork PR
    /// it was made for or pushes to. Unless the branch pushes to that PR's
    /// head, its assigned PRs, whose heads are not the branch, become
    /// related. The reservation goes in the same transaction. The diff
    /// still compares with the starting commit.
    pub(super) async fn commit_creation(
        &self,
        workspace: &Workspace,
        intent: BranchIntent,
    ) -> Result<()> {
        let id = workspace.id.clone();
        let builds_on = match workspace.at() {
            Some(StartingCommit {
                made_for: Some(MadeFor::Pr(number)),
                ..
            }) => Some(*number),
            Some(_) => None,
            None => workspace.builds_on,
        };
        let relates = intent.kind != ChangeKind::PullHead;
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                tx.execute(
                    "UPDATE workspaces SET branch=?2,start_commit=NULL,made_for=NULL,builds_on=?3
                     WHERE id=?1",
                    params![id, intent.branch, builds_on],
                )?;
                if relates {
                    records.links().relate_assigned_prs(tx, &id)?;
                }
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
