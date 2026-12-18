//! Removing a worktree for every space with access to it, as `shoal
//! worktree rm` does: once a checkpoint keeps its unsaved files, the
//! worktree goes, and a removal record keyed by the worktree keeps that
//! checkpoint and the accesses the removal ended for its restore.
use anyhow::{Context as _, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;

use super::super::{Removal, Stage};
use super::removal::{WorktreeRemoval, WorktreeStage};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::fsutil::off_runtime;
use crate::model::{KeptWorktree, Workspace};
use crate::state::WorkspaceState;

const FOR_ALL: Removal<'static> = Removal::ForAll;

impl Spaces {
    /// Removes `worktree`, whose worker is gone, for every space with
    /// access to it, and tells each but `caller`. Its stages act as
    /// `caller` when it has access, else as another space with access.
    pub async fn remove_unworked_worktree(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        caller: Option<&SpaceId>,
    ) -> Result<WorktreeRemoval> {
        let acting = crate::accesses::records::acting_in(&self.store.state(), worktree, caller)
            .with_context(|| format!("no space has access to worktree {worktree}"))?;
        let workspace = self.workspace_in(&acting, worktree).await?;
        let lifecycle = self.reserve_worktree(daemon, &workspace, FOR_ALL).await?;
        let replaced = lifecycle.previous();
        if let Err(error) = ensure_removable(&self.store.state(), worktree) {
            self.release_lifecycle(lifecycle, workspace.error.clone())
                .await?;
            return Err(error);
        }
        // Boxed, as the removal of a space boxes its steps.
        let removed = Box::pin(self.remove_reserved_worktree(daemon, &workspace, replaced, caller));
        match removed.await {
            Ok((stage, removed)) => {
                lifecycle.end();
                Ok(self.complete_worktree_removal(daemon, stage, removed).await)
            }
            Err(error) => {
                let failed = self.failed_worktree_removal(&workspace, replaced, FOR_ALL, error);
                let (unready, error) = failed.await;
                self.forget_record_of_kept_worktree(&workspace).await;
                let (state, message) = match unready {
                    true => (WorkspaceState::Failed, Some(format!("{error:#}"))),
                    false => (replaced, workspace.error.clone()),
                };
                self.finish_lifecycle(lifecycle, state, message).await?;
                Err(error)
            }
        }
    }

    /// Checks the worktree, runs its pre-remove hook and stops what runs
    /// there, then once a last check passes keeps its removal record,
    /// deletes it and ends every access to it. `replaced` is the lifecycle
    /// state its reservation replaced.
    async fn remove_reserved_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        replaced: WorkspaceState,
        caller: Option<&SpaceId>,
    ) -> Result<(WorktreeStage, WorktreeRemoval)> {
        let stage = (self.begin_worktree_removal(daemon, workspace, replaced, FOR_ALL))
            .await?
            .for_every_space();
        (self.check_worktree_removal(daemon, &stage, FOR_ALL, Stage::Initial, &[])).await?;
        self.run_held_removal_hook(daemon, &stage).await?;
        // After the hook, so the final inspection and the checkpoint include
        // the files these processes write as they stop.
        let ties = stage.ties(FOR_ALL);
        (self.stop_worktree_processes(daemon, workspace, ties, stage.common_dir())).await?;
        let last =
            (self.check_worktree_removal(daemon, &stage, FOR_ALL, Stage::Final, &[])).await?;
        let kept = self.keep_removed_worktree(daemon, &stage, None).await?;
        let removed =
            (self.delete_worktree(daemon, &stage, FOR_ALL, last.as_ref(), kept.as_ref())).await?;
        let worktree = &workspace.repository.worktree.id;
        self.end_removed_worktree(daemon, worktree, caller).await?;
        Ok((stage, removed))
    }

    /// Records the worktree of `stage` for its restore, at a checkpoint of
    /// its HEAD and unsaved files, with every access to it and `worker`, the
    /// space that works there again on restore. One whose directory an
    /// earlier attempt already deleted keeps the record that attempt wrote,
    /// if any.
    pub(in crate::lifecycle) async fn keep_removed_worktree(
        &self,
        daemon: &dyn Daemon,
        stage: &WorktreeStage,
        worker: Option<SpaceId>,
    ) -> Result<Option<KeptWorktree>> {
        if !stage.present() {
            return Ok(None);
        }
        let checkpoint = self.removal_checkpoint(daemon, stage).await?;
        let worktree = &stage.workspace().repository.worktree;
        let kept = *crate::restore::records::kept_worktree(worktree, checkpoint);
        let record = kept.clone();
        (self.store)
            .write(move |tx| {
                crate::worktree_removals::records::keep(tx, &record, worker);
                Ok(())
            })
            .await?;
        Ok(Some(kept))
    }

    /// Forgets the record a failed removal of the worktree of `workspace`
    /// wrote while the worktree's directory is still there, so no restore
    /// takes a worktree that is here. A directory an attempt deleted keeps
    /// the record, whose checkpoint keeps its files for the retry. Runs on
    /// a removal's error path, so a failure here is logged and the
    /// removal's own error and release go on.
    pub(in crate::lifecycle) async fn forget_record_of_kept_worktree(&self, workspace: &Workspace) {
        if !matches!(off_runtime::try_exists(&workspace.path).await, Ok(true)) {
            return;
        }
        let worktree = workspace.repository.worktree.id.clone();
        let forgotten = (self.store)
            .write(move |tx| {
                crate::worktree_removals::records::forget(tx, &worktree);
                Ok(())
            })
            .await;
        if let Err(error) = forgotten {
            crate::log!(
                "the removal record of worktree {} stays after its removal failed: {error:#}",
                workspace.repository.worktree.number
            );
        }
    }

    /// Ends every access to `worktree` with its record, telling each space
    /// but `caller` that its access ended.
    async fn end_removed_worktree(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        caller: Option<&SpaceId>,
    ) -> Result<()> {
        let (worktree, caller) = (worktree.clone(), caller.cloned());
        let told = (self.store)
            .write(move |tx| {
                let state = tx.state();
                let told =
                    crate::accesses::records::told_of_removal(&state, &worktree, caller.as_ref());
                crate::spaces::records::remove_worktree(tx, &worktree)?;
                Ok(told)
            })
            .await?;
        self.follow_up(daemon, told).await
    }
}

/// Refuses a worktree a space works in again, or one a space the user holds
/// holds.
fn ensure_removable(state: &shoal_store::State, worktree: &WorktreeId) -> Result<()> {
    super::super::space_removal::ensure_unworked(state, worktree)?;
    crate::holds::ensure_no_user_held_holder(state, worktree)
}
