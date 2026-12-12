use crate::Spaces;
use anyhow::{Context as _, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_refs::BranchName;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::workspace_records::StoredHead;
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
    /// A worktree's unfinished branch change, which goes with the
    /// worktree.
    pub(crate) IntentKind(StoredIntent) kind workspace_renames {
        const REFERENCES: &'static [Reference<StoredIntent>] = &[Reference::kind::<shoal_store::workspace_records::WorkspaceKind>("worktree",
            |intent| Some(Key::new(intent.worktree_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(intent: &StoredIntent) -> Key {
            Key::new(intent.worktree_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = IntentWriter;
    samples = tests::intents();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredIntent {
    worktree_id: WorktreeId,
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
        let worktree_id = shoal_store::spaces::worktree_of(&tx.state(), workspace_id)
            .context("the workspace has no worktree")?;
        let intent = StoredIntent {
            worktree_id,
            kind: self.kind,
            branch: self.branch.clone(),
        };
        tx.put(&IntentWriter::new(), intent);
        Ok(())
    }
}

/// Whether the workspace `id` has an unfinished branch change.
pub fn changing_branch(state: &State, id: &SpaceId) -> bool {
    intent_key(state, id).is_some_and(|key| state.get::<IntentKind>(&key).is_some())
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
        let key = intent_key(&state, workspace_id);
        let stored = key.and_then(|key| state.get::<IntentKind>(&key));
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
        let repository_id = workspace.repository_id().clone();
        let old_base = git::local_ref(workspace.require_branch("renaming a branch")?);
        self.store
            .write(move |tx| {
                let before = branch(tx, &id);
                let renamed = StoredHead::Branch(intent.branch.clone());
                crate::spaces::records::update_workspace(tx, &id, |row| row.head = renamed);
                journal_renamed(tx, &id, before)?;
                let new_base = git::local_ref(&intent.branch);
                rebase_refs(tx, &repository_id, &old_base, &new_base);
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
                crate::spaces::records::update_workspace(tx, &id, |row| {
                    row.head = StoredHead::Branch(intent.branch.clone());
                    row.builds_on = builds_on;
                });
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
    if let Some(key) = intent_key(&tx.state(), workspace_id) {
        tx.remove(&IntentWriter::new(), &key);
    }
}

/// The key of the intent of the worktree the workspace `id` works in,
/// while it has one.
fn intent_key(state: &State, id: &SpaceId) -> Option<Key> {
    let worktree = shoal_store::spaces::worktree_of(state, id)?;
    Some(Key::new(worktree.as_str()))
}

/// Have the workspaces of the repository `repository` whose base came
/// from the ref `old` name the ref `new` instead.
fn rebase_refs(tx: &Write<'_>, repository: &RepositoryId, old: &str, new: &str) {
    let state = tx.state();
    let rebased: Vec<SpaceId> = (shoal_store::spaces::workspace_rows_of(&state, repository))
        .into_iter()
        .filter(|workspace| {
            workspace.base().and_then(|base| base.reference.as_deref()) == Some(old)
        })
        .filter_map(|workspace| Some(shoal_store::spaces::worker(&state, workspace)?.id.clone()))
        .collect();
    for id in &rebased {
        crate::spaces::records::update_workspace(tx, id, |row| {
            if let Some(base) = row.base_mut() {
                base.reference = Some(new.to_owned());
            }
        });
    }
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
