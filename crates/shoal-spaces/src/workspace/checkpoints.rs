use crate::Spaces;
use crate::daemon::Daemon;
use shoal_daemon_base::gates::Gate;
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
        let workspace = self.reread(&workspace).await?;
        crate::target_checks::checkpointed(workspace.state).require()?;
        if let Some(name) = &name {
            shoal_core::worktree_names::check_checkpoint_name(name)?;
        }
        self.verify_worktree(daemon, &workspace).await?;
        self.checkpoint(daemon, &workspace, CheckpointCause::Manual, name)
            .await
    }

    /// The wrapper cannot register for restore or settle its restart until
    /// this returns. A later snapshot could include the resumed agent's edits.
    pub async fn checkpoint_before_resume(&self, daemon: &dyn Daemon, workspace_id: &SpaceId) {
        let Ok(workspace) = self.workspace_by_id(workspace_id).await else {
            return;
        };
        let id = workspace.repository_id();
        let Some(git) = self.gates.try_lock_git(id) else {
            log!(
                "skipping checkpoint of {} before resume: {}",
                workspace.name,
                self.gates.git_contention(id)
            );
            return;
        };
        let repositories = daemon.repositories();
        let selector = crate::repository::Selector::from(id);
        if repositories.repository(selector).await.is_err()
            || repositories.ensure_available(id).await.is_err()
        {
            return;
        }
        self.save_agent_checkpoint(daemon, &workspace, git).await;
    }

    pub async fn checkpoint_after_agent(&self, daemon: &dyn Daemon, workspace_id: &SpaceId) {
        let Ok(workspace) = self.workspace_by_id(workspace_id).await else {
            return;
        };
        let Ok((_repo, git)) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(workspace.repository_id()))
            .await
        else {
            return;
        };
        self.save_agent_checkpoint(daemon, &workspace, git).await;
    }

    async fn save_agent_checkpoint(&self, daemon: &dyn Daemon, before: &Workspace, _git: Gate) {
        // A repository move holds this gate. Check the same worktree at its current path.
        let Ok(workspace) = self.workspace_by_id(&before.id).await else {
            return;
        };
        if workspace.repository_id() != before.repository_id()
            || workspace.repository.worktree.id != before.repository.worktree.id
            || !matches!(
                workspace.state,
                WorkspaceState::Ready | WorkspaceState::Stopping
            )
        {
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

    /// Except for a manual checkpoint, one that would keep what the latest
    /// already keeps extends that one instead.
    pub async fn checkpoint(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        cause: CheckpointCause,
        name: Option<String>,
    ) -> Result<Checkpoint> {
        let next = self.snapshot(daemon, workspace, cause, name).await?;
        let unchanged = match cause {
            CheckpointCause::Manual => None,
            _ => self.unchanged_checkpoint(daemon, workspace, &next).await?,
        };
        let kept = match unchanged {
            Some(latest) => latest,
            None => self.save_checkpoint(daemon, next).await?,
        };
        // Callers overwrite or delete the files it keeps, and only its record
        // keeps its commit from expiring.
        self.store.sync().await?;
        Ok(kept)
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
        let workspace = self.reread(workspace).await?;
        self.verify_worktree(daemon, &workspace).await?;
        let now = self
            .snapshot(daemon, &workspace, CheckpointCause::Manual, None)
            .await?;
        keeps_same(&repo.path, checkpoint, &now).await
    }

    /// Points the commit's ref at it first, then records the snapshot, so a
    /// record never outlives a missing ref. A ref a failed record left goes
    /// with the next expiry pass, which the checkpoint mutex keeps from running
    /// in between.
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

    /// Nothing but the caller's own execution may run in the workspace
    /// meanwhile.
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
            workspace: self.reread(&workspace).await?,
            checkpoint,
            replaced,
        })
    }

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
        let unkept = git::checkpoint::unkept_collisions(
            path,
            checkpoint.head.as_str(),
            checkpoint.commit.as_str(),
        )
        .await?;
        ensure!(
            unkept.is_empty(),
            "checkpoint {} would overwrite files no checkpoint keeps; move them first: {}",
            checkpoint.number,
            unkept.join(", ")
        );
        Ok(())
    }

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

    /// The files gate keeps the deletion of the removed space's files from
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
                Ok(())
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

pub fn insert_numbered(tx: &Write<'_>, checkpoint: &Checkpoint) -> CheckpointNumber {
    let number = numbers::take(tx, &checkpoint.worktree_id);
    let record = Checkpoint {
        number,
        ..checkpoint.clone()
    };
    rows::put(tx, &record);
    record.number
}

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

pub fn unexpired_in(state: &State, repository_id: &RepositoryId) -> bool {
    let now = UnixTime::now();
    (rows::of_repository(state, repository_id).iter()).any(|checkpoint| checkpoint.expires_at > now)
}

/// Leaves room in a protocol frame for the envelope.
pub const PAGE_BYTES: usize = crate::protocol::MAX_FRAME / 2;

fn checkpoint_page(
    db: &Read<'_>,
    worktree_id: &WorktreeId,
    after: CheckpointNumber,
) -> Result<Vec<Checkpoint>> {
    page(retention::after(db, worktree_id, after)?)
}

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
mod received;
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
    pub fn of(checkpoint: &Checkpoint) -> Option<Self> {
        (checkpoint.commit != checkpoint.head).then(|| Self {
            head: checkpoint.head.clone(),
            snapshot: checkpoint.commit.clone(),
        })
    }
}

/// The worktree is still at the removed HEAD, and the workspace cannot be used
/// yet.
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
