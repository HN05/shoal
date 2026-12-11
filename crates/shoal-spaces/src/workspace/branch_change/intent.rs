use crate::Spaces;
use anyhow::{Result, ensure};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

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
    /// A workspace's unfinished branch change, which goes with the
    /// workspace.
    pub(crate) IntentKind(StoredIntent) kind workspace_renames {
        const REFERENCES: &'static [Reference<StoredIntent>] = &[Reference::kind::<shoal_store::workspace_records::WorkspaceKind>("workspace",
            |intent| Some(Key::new(intent.workspace_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(intent: &StoredIntent) -> Key {
            Key::new(intent.workspace_id.as_str())
        }

        fn space(intent: &StoredIntent) -> Option<SpaceId> {
            Some(intent.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = IntentWriter;
    samples = tests::intents();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredIntent {
    workspace_id: SpaceId,
    kind: ChangeKind,
    /// The branch the workspace moves to.
    branch: BranchName,
}

/// The workspace's name stays.
pub(super) struct BranchIntent {
    pub branch: BranchName,
    pub kind: ChangeKind,
}

impl BranchIntent {
    /// Runs in the caller's transaction. Refuses a workspace that has an
    /// unfinished branch change already.
    pub(super) fn record(&self, tx: &Write<'_>, workspace_id: &SpaceId) -> Result<()> {
        ensure_unchanging(&tx.state(), workspace_id)?;
        let intent = StoredIntent {
            workspace_id: workspace_id.clone(),
            kind: self.kind,
            branch: self.branch.clone(),
        };
        tx.put(&IntentWriter::new(), intent);
        Ok(())
    }
}

/// Whether the workspace `id` has an unfinished branch change.
pub fn changing_branch(state: &State, id: &SpaceId) -> bool {
    state.get::<IntentKind>(&Key::new(id.as_str())).is_some()
}

/// Fail while the workspace `id` has an unfinished branch change, which
/// lifecycle operations wait for the repair of.
pub(crate) fn ensure_unchanging(state: &State, id: &SpaceId) -> Result<()> {
    ensure!(
        !changing_branch(state, id),
        "workspace has an unfinished branch change; run its shoal branch command again to finish it"
    );
    Ok(())
}

impl Spaces {
    pub(super) async fn branch_intent(
        &self,
        workspace_id: &SpaceId,
    ) -> Result<Option<BranchIntent>> {
        let state = self.store.state();
        let stored = state.get::<IntentKind>(&Key::new(workspace_id.as_str()));
        Ok(stored.map(|stored| BranchIntent {
            branch: stored.branch.clone(),
            kind: stored.kind,
        }))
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
                let before = branch(tx, &id);
                tx.execute(
                    "UPDATE workspaces SET branch=?2 WHERE id=?1",
                    params![id, intent.branch],
                )?;
                crate::spaces::records::put_records(tx, &id)?;
                journal_renamed(tx, &id, before)?;
                let rebased = tx
                    .prepare(
                        "UPDATE workspaces SET base_ref=?3
                         WHERE id IN (SELECT id FROM spaces WHERE repository_id=?1)
                            AND base_ref=?2
                         RETURNING id",
                    )?
                    .query_map(
                        params![repository_id, old_base, git::local_ref(&intent.branch)],
                        |row| row.get::<_, SpaceId>(0),
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                for rebased in &rebased {
                    crate::spaces::records::put_records(tx, rebased)?;
                }
                release(tx, &id);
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
                let before = branch(tx, &id);
                tx.execute(
                    "UPDATE workspaces SET branch=?2,start_commit=NULL,made_for=NULL,builds_on=?3
                     WHERE id=?1",
                    params![id, intent.branch, builds_on],
                )?;
                crate::spaces::records::put_records(tx, &id)?;
                journal_renamed(tx, &id, before)?;
                if relates {
                    records.links().relate_assigned_prs(tx, &id)?;
                }
                release(tx, &id);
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
        self.store
            .write(move |tx| {
                release(tx, &id);
                Ok(())
            })
            .await
    }
}

fn release(tx: &Write<'_>, workspace_id: &SpaceId) {
    tx.remove(&IntentWriter::new(), &Key::new(workspace_id.as_str()));
}

/// The branch the workspace `id` records, while it has one.
fn branch(tx: &Write<'_>, id: &SpaceId) -> Option<BranchName> {
    let state = tx.state();
    shoal_store::spaces::workspace_row(&state, id).and_then(|workspace| workspace.branch().cloned())
}

/// Journal that the workspace `id` is on another branch than `before`.
fn journal_renamed(tx: &Write<'_>, id: &SpaceId, before: Option<BranchName>) -> Result<()> {
    if branch(tx, id) == before {
        return Ok(());
    }
    shoal_store::journal::append(tx, id, shoal_protocol::events::SpaceEvent::Renamed)
}

#[cfg(test)]
mod tests;
