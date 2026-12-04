//! The stored branch intent: the reserved branch a workspace is moving to.
use crate::Spaces;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use shoal_store::Write;
use shoal_store::records::Json;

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

shoal_store::stored_record! {
    /// What a branch intent keeps beside its workspace and kind.
    IntentRecord(StoredIntent) in workspace_renames.record;
    samples = vec![StoredIntent { branch: BranchName::from("fix-9") }];
}

/// What a branch intent's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredIntent {
    /// The branch the workspace moves to.
    branch: BranchName,
}

/// The workspace's name stays.
pub(super) struct BranchIntent {
    pub branch: BranchName,
    pub kind: ChangeKind,
}

impl BranchIntent {
    /// Runs in the caller's transaction.
    pub(super) fn record(&self, db: &Write<'_>, workspace_id: &SpaceId) -> Result<()> {
        let record = StoredIntent {
            branch: self.branch.clone(),
        };
        db.execute(
            "INSERT INTO workspace_renames(workspace_id,kind,record) VALUES (?1,?2,?3)",
            params![workspace_id, self.kind, Json::<IntentRecord>::new(record)],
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
                        "SELECT kind,record FROM workspace_renames WHERE workspace_id=?1",
                        [id],
                        |row| {
                            let stored = row.get::<_, Json<IntentRecord>>(1)?.into_inner();
                            Ok(BranchIntent {
                                branch: stored.branch,
                                kind: row.get(0)?,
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
        let repository_id = Some(workspace.repository_id().clone());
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

    /// Record that the workspace `id` is renaming its branch to `branch`.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn record_rename_intent(&self, id: &SpaceId, branch: &str) -> Result<()> {
        let id = id.to_owned();
        let intent = BranchIntent {
            branch: BranchName::from(branch),
            kind: ChangeKind::Rename,
        };
        self.store.write(move |db| intent.record(db, &id)).await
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
