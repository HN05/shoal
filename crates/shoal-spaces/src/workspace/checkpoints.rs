//! Checkpoints: a workspace's HEAD and unsaved files, kept under private
//! refs until they expire.
use crate::Spaces;
use crate::daemon::Daemon;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::{Read, State, Write};

use anyhow::{Context, Result, bail, ensure};
use shoal_refs::{BranchName, CommitId};
use std::path::Path;

use crate::{
    git, log,
    model::{Checkpoint, CheckpointCause, RemovedSpace, RestoredCheckpoint, Workspace},
    scope::Caller,
    state::WorkspaceState,
    time::UnixTime,
};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::space_names::SpaceSelector;

mod prune;
pub(crate) use prune::PendingPrunes;

impl Spaces {
    pub async fn take_checkpoint(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: Option<String>,
    ) -> Result<Checkpoint> {
        let workspace = self.workspace(selector).await?;
        // A repository move holds this gate; the workspace may have moved.
        let (_repo, _git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let workspace = self.workspace_by_id(&workspace.id).await?;
        crate::target_checks::checkpointed(workspace.state).require()?;
        if let Some(name) = &name {
            shoal_core::worktree_names::check_checkpoint_name(name)?;
        }
        self.verify_worktree(daemon, &workspace).await?;
        self.checkpoint(daemon, &workspace, CheckpointCause::Manual, name)
            .await
    }

    /// Runs when an agent exits or is stopped. A workspace in another
    /// lifecycle operation, or removed meanwhile, takes none. A failure is
    /// only logged.
    pub async fn checkpoint_after_agent(&self, daemon: &dyn Daemon, workspace_id: &SpaceId) {
        let Ok(workspace) = self.workspace_by_id(workspace_id).await else {
            return;
        };
        // A repository move holds this gate; the workspace may have moved.
        let Ok((_repo, _git)) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(workspace.repository_id()))
            .await
        else {
            return;
        };
        let Ok(workspace) = self.workspace_by_id(workspace_id).await else {
            return;
        };
        if !matches!(
            workspace.state,
            WorkspaceState::Ready | WorkspaceState::Stopping
        ) {
            return;
        }
        let taken = async {
            self.verify_worktree(daemon, &workspace).await?;
            self.checkpoint(daemon, &workspace, CheckpointCause::AgentStopped, None)
                .await
        }
        .await;
        if let Err(error) = taken {
            log!("checkpoint of {} not taken: {error:#}", workspace.name);
        }
    }

    /// Keeps the unsaved files within the archive limit where the cause is
    /// capped. Except for a manual checkpoint, one that would keep what the
    /// latest already keeps extends that one instead.
    pub async fn checkpoint(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: CheckpointCause,
        name: Option<String>,
    ) -> Result<Checkpoint> {
        let next = self.snapshot(daemon, workspace, cause, name).await?;
        if cause != CheckpointCause::Manual
            && let Some(latest) = self.unchanged_checkpoint(daemon, workspace, &next).await?
        {
            return Ok(latest);
        }
        self.save_checkpoint(daemon, next).await
    }

    pub async fn unchanged_since(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        checkpoint: &Checkpoint,
    ) -> Result<bool> {
        // A repository move holds this gate; the workspace may have moved.
        let (repo, _git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let workspace = self.workspace_by_id(&workspace.id).await?;
        self.verify_worktree(daemon, &workspace).await?;
        let now = self
            .snapshot(daemon, &workspace, CheckpointCause::Manual, None)
            .await?;
        keeps_same(&repo.path, checkpoint, &now).await
    }

    /// Points the commit's ref at it first, then records the snapshot under
    /// the workspace's next number, so a record never outlives a missing
    /// ref. A ref a failed record left goes with the next expiry pass, which
    /// the checkpoint mutex keeps from running in between.
    async fn save_checkpoint(
        &self,
        daemon: &dyn Daemon,
        mut checkpoint: Checkpoint,
    ) -> Result<Checkpoint> {
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(&checkpoint.repository_id))
            .await?;
        let _refs = self.gates.lock_checkpoints().await;
        let reference = git::checkpoint::reference(&checkpoint.commit);
        git::checkpoint::save(&repo.path, &reference, &checkpoint.commit).await?;
        let record = checkpoint.clone();
        checkpoint.number = self
            .store
            .write(move |tx| Ok(insert_numbered(tx, &record)))
            .await?;
        Ok(checkpoint)
    }

    /// Moves its expiry to that of `next`.
    async fn unchanged_checkpoint(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        next: &Checkpoint,
    ) -> Result<Option<Checkpoint>> {
        let id = workspace.repository.worktree.id.clone();
        let Some(mut latest) = self.store.read(move |db| latest(db, &id)).await? else {
            return Ok(None);
        };
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        if !keeps_same(&repo.path, &latest, next).await? {
            return Ok(None);
        }
        latest.expires_at = latest.expires_at.max(next.expires_at);
        let record = latest.clone();
        let extended = self.store.write(move |db| Ok(extend(db, &record))).await?;
        Ok(extended.then_some(latest))
    }

    /// Numbered after `after`, oldest first, small enough for one protocol
    /// frame. `None` when no workspace has that name or ID.
    pub async fn checkpoints(
        &self,
        selector: &SpaceSelector,
        after: Option<CheckpointNumber>,
    ) -> Result<Option<Vec<Checkpoint>>> {
        let Ok(workspace) = self.workspace(selector).await else {
            return Ok(None);
        };
        let id = workspace.repository.worktree.id;
        self.store
            .read(move |db| checkpoint_page(db, &id, after.unwrap_or_default()))
            .await
            .map(Some)
    }

    pub async fn numbered_checkpoint(
        &self,
        workspace: &Workspace,
        number: CheckpointNumber,
    ) -> Result<Checkpoint> {
        let id = workspace.repository.worktree.id.clone();
        let (name, space) = (workspace.name.clone(), workspace.number);
        self.store
            .read(move |db| find(db, &id, number))
            .await?
            .with_context(|| {
                format!(
                    "workspace {name} has no checkpoint {number}; shoal restore {space} lists them",
                    space = shoal_selectors::Selector::from(space)
                )
            })
    }

    /// Keeps the current state in another checkpoint first. Nothing but the
    /// caller's own execution may run in the workspace meanwhile.
    pub async fn restore_checkpoint(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        number: CheckpointNumber,
        caller: &Caller,
    ) -> Result<RestoredCheckpoint> {
        let workspace = self.workspace(selector).await?;
        let checkpoint = self.numbered_checkpoint(&workspace, number).await?;
        let reserved = self
            .reserve_lifecycle(&workspace.id, WorkspaceState::Restoring)
            .await?;
        let result = self
            .rewind(daemon, &workspace, &checkpoint, caller.execution_id())
            .await;
        self.release_lifecycle(
            reserved,
            result
                .as_ref()
                .err()
                .map(|e| format!("{e:#}"))
                .or(workspace.error.clone()),
        )
        .await?;
        let replaced = result?;
        self.touch(&workspace.id).await;
        Ok(RestoredCheckpoint {
            workspace: self.workspace_by_id(&workspace.id).await?,
            checkpoint,
            replaced,
        })
    }

    /// Refuses a checkpoint that could not keep the unsaved files.
    async fn rewind(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        checkpoint: &Checkpoint,
        own_execution: Option<&ExecutionId>,
    ) -> Result<Checkpoint> {
        self.ensure_rewindable(daemon, workspace, checkpoint, own_execution)
            .await?;
        let replaced = self
            .checkpoint(daemon, workspace, CheckpointCause::Restore, None)
            .await?;
        ensure!(
            !replaced.files_omitted,
            "checkpoint {} could not keep the workspace's unsaved files; commit or remove them first",
            replaced.number
        );
        let _git = self.gates.lock_git(workspace.repository_id()).await;
        git::checkpoint::rewind(
            &workspace.path,
            checkpoint.head.as_str(),
            checkpoint.commit.as_str(),
        )
        .await
        .with_context(|| {
            format!(
                "restore to checkpoint {} failed; checkpoint {} keeps the state before it",
                checkpoint.number, replaced.number
            )
        })?;
        Ok(replaced)
    }

    /// Refuses a rewind that would delete ignored files, disturb another
    /// execution or a Git operation, or switch branches.
    async fn ensure_rewindable(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        checkpoint: &Checkpoint,
        own_execution: Option<&ExecutionId>,
    ) -> Result<()> {
        self.ensure_no_other_execution(workspace, own_execution)
            .await?;
        let git_dir = self.verified_git_dir(daemon, workspace).await?;
        let path = &workspace.path;
        ensure!(
            !git::status::operation_in_progress_at(path, &git_dir).await?,
            "a Git operation is under way in the workspace; finish or abort it first"
        );
        let branch = git::checked_out_branch(path).await?;
        ensure!(
            checkpoint.branch == branch,
            "checkpoint {} is on {}; the workspace is on {}",
            checkpoint.number,
            branch_label(checkpoint.branch.as_ref()),
            branch_label(branch.as_ref())
        );
        let ignored = git::checkpoint::ignored_collisions(
            path,
            checkpoint.head.as_str(),
            checkpoint.commit.as_str(),
        )
        .await?;
        ensure!(
            ignored.is_empty(),
            "checkpoint {} would overwrite ignored files no checkpoint keeps; move them first: {}",
            checkpoint.number,
            ignored.join(", ")
        );
        Ok(())
    }

    /// The refusal names the command that stops the other execution.
    pub(super) async fn ensure_no_other_execution(
        &self,
        workspace: &Workspace,
        own: Option<&ExecutionId>,
    ) -> Result<()> {
        if let Some(execution) = self.other_execution(&workspace.id, own).await? {
            bail!(
                "execution {execution} runs in the workspace; stop it with shoal stop {} first",
                shoal_selectors::Selector::from(workspace.number)
            );
        }
        Ok(())
    }

    async fn other_execution(
        &self,
        workspace_id: &SpaceId,
        own: Option<&ExecutionId>,
    ) -> Result<Option<ExecutionId>> {
        let executions = self.records.executions();
        let others = executions.other_executions(&self.store.state(), Some(workspace_id), own);
        Ok(others.into_iter().next().map(|(_, execution)| execution))
    }

    /// Takes, at once, the removal record the restore opened the space under
    /// its ID from, with what keeps its attached files from expiring, and
    /// records the restore. Its checkpoints, events and files stay. The
    /// files gate keeps the deletion of the removed space's files from
    /// coming between.
    pub async fn adopt_removal(&self, removed: &RemovedSpace) -> Result<()> {
        let _files = match &removed.repository_id {
            Some(repository) => Some(self.gates.lock_message_files(repository).await),
            None => None,
        };
        let id = removed.space_id.clone();
        self.store
            .write(move |tx| {
                crate::workspace_files::restore(tx, &id)?;
                crate::events::record(
                    tx,
                    &id,
                    crate::events::SpaceEvent::Restored,
                    crate::model::EventCause::Manual,
                    None,
                )?;
                crate::restore::records::forget(tx, &id)
            })
            .await
    }
}

async fn keeps_same(repo: &std::path::Path, kept: &Checkpoint, next: &Checkpoint) -> Result<bool> {
    if (&kept.branch, &kept.head, kept.files_omitted)
        != (&next.branch, &next.head, next.files_omitted)
    {
        return Ok(false);
    }
    git::checkpoint::same_files(repo, kept.commit.as_str(), next.commit.as_str()).await
}

fn branch_label(branch: Option<&BranchName>) -> String {
    branch.map_or_else(
        || "a detached HEAD".to_owned(),
        |branch| format!("branch {branch}"),
    )
}

/// Runs in the caller's transaction.
pub fn insert_numbered(tx: &Write<'_>, checkpoint: &Checkpoint) -> CheckpointNumber {
    let number = numbers::take(tx, &checkpoint.worktree_id);
    let record = Checkpoint {
        number,
        ..checkpoint.clone()
    };
    rows::put(tx, &record);
    record.number
}

/// Give the stored `checkpoint` its `expires_at`. False when it expired
/// meanwhile.
fn extend(tx: &Write<'_>, checkpoint: &Checkpoint) -> bool {
    let stored = rows::get(&tx.state(), &checkpoint.worktree_id, checkpoint.number);
    let Some(stored) = stored.filter(|stored| stored.expires_at > UnixTime::now()) else {
        return false;
    };
    let expires_at = checkpoint.expires_at;
    rows::put(
        tx,
        &Checkpoint {
            expires_at,
            ..stored
        },
    );
    true
}

/// Keep the checkpoints of the worktree `id` until `until` at least.
pub(crate) fn keep_until(tx: &Write<'_>, id: &WorktreeId, until: UnixTime) {
    for checkpoint in rows::of_worktree(&tx.state(), id) {
        if checkpoint.expires_at < until {
            rows::put(
                tx,
                &Checkpoint {
                    expires_at: until,
                    ..checkpoint
                },
            );
        }
    }
}

/// Expire the checkpoints of the worktree `id`, or every checkpoint
/// without one, for a test of what expiry forgets.
#[cfg(any(test, feature = "test-support"))]
pub fn expire(tx: &Write<'_>, id: Option<&WorktreeId>) {
    let state = tx.state();
    let checkpoints: Vec<Checkpoint> = match id {
        Some(id) => rows::of_worktree(&state, id),
        None => (state.all::<rows::CheckpointKind>().cloned())
            .map(Checkpoint::from)
            .collect(),
    };
    for checkpoint in checkpoints {
        let expires_at = UnixTime::from_seconds(0);
        rows::put(
            tx,
            &Checkpoint {
                expires_at,
                ..checkpoint
            },
        );
    }
}

/// Whether the repository `repository_id` has a checkpoint that has not
/// expired.
pub fn unexpired_in(state: &State, repository_id: &RepositoryId) -> bool {
    let now = UnixTime::now();
    (rows::of_repository(state, repository_id).iter()).any(|checkpoint| checkpoint.expires_at > now)
}

/// Leave room in a protocol frame for the envelope.
pub const PAGE_BYTES: usize = crate::protocol::MAX_FRAME / 2;

/// Oldest first, as many as fit in [`PAGE_BYTES`] and at least one.
fn checkpoint_page(
    db: &Read<'_>,
    worktree_id: &WorktreeId,
    after: CheckpointNumber,
) -> Result<Vec<Checkpoint>> {
    page(retention::after(db, worktree_id, after)?)
}

/// The first of `checkpoints` that fit in [`PAGE_BYTES`], and at least one.
fn page(checkpoints: Vec<Checkpoint>) -> Result<Vec<Checkpoint>> {
    let (mut page, mut bytes) = (Vec::new(), 0);
    for checkpoint in checkpoints {
        bytes += serde_json::to_string(&checkpoint)?.len() + 1;
        if bytes > PAGE_BYTES && !page.is_empty() {
            break;
        }
        page.push(checkpoint);
    }
    Ok(page)
}

mod expiry;
pub(crate) mod numbers;
mod retention;
pub(crate) mod rows;
mod snapshot;

pub(super) use retention::find;
pub use retention::{latest, worktree_checkpoints};

pub struct RestoredFiles {
    pub head: CommitId,
    pub snapshot: CommitId,
}

impl RestoredFiles {
    /// None when the checkpoint kept none.
    pub fn of(checkpoint: &Checkpoint) -> Option<Self> {
        (checkpoint.commit != checkpoint.head).then(|| Self {
            head: checkpoint.head.clone(),
            snapshot: checkpoint.commit.clone(),
        })
    }
}

/// The worktree is still at the removed HEAD, and the workspace cannot be
/// used yet.
pub async fn write_files(worktree: &Path, files: &RestoredFiles) -> Result<()> {
    let head = git::revision(worktree, "HEAD", git::run).await?;
    ensure!(
        head.trim() == files.head,
        "the branch moved during the restore; apply the unsaved files with git cherry-pick --no-commit {}",
        files.snapshot
    );
    git::checkpoint::apply(worktree, files.snapshot.as_str()).await
}

#[cfg(test)]
mod tests;
