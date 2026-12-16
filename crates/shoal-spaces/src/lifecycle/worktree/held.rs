//! The worktrees whose worker is gone that go with the removal record of
//! their last holder: each removed as a parent's removal takes a child's,
//! once a checkpoint keeps its unsaved files.
use anyhow::Result;

use super::super::{Removal, Stage};
use super::removal::{WorktreeRemoval, WorktreeStage};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{KeptHeldWorktree, Workspace};
use crate::removal::{IdleRestore, Inspection};
use crate::state::WorkspaceState;

/// The held worktrees one removal takes, as their stages found them.
#[derive(Default)]
pub struct HeldStages(Vec<WorktreeStage>);

impl HeldStages {
    pub fn into_stages(self) -> Vec<WorktreeStage> {
        self.0
    }
}

impl Spaces {
    /// Begins the removal of each worktree of `held`, as its holder acts in
    /// it, with the state its reservation replaced.
    pub(in crate::lifecycle) async fn begin_held_removals(
        &self,
        daemon: &dyn Daemon,
        held: &[(Workspace, WorkspaceState)],
        removal: Removal<'_>,
    ) -> Result<HeldStages> {
        let mut stages = Vec::new();
        for (workspace, replaced) in held {
            let stage =
                self.begin_worktree_removal(daemon, workspace, *replaced, removal.of_child());
            stages.push(stage.await?.held());
        }
        Ok(HeldStages(stages))
    }

    /// Checks each held worktree at `stage`, disregarding the `cancelled`
    /// restores. Returns the inspections its deletion proceeds with.
    pub(in crate::lifecycle) async fn check_held_removals(
        &self,
        daemon: &dyn Daemon,
        held: &HeldStages,
        removal: Removal<'_>,
        stage: Stage,
        cancelled: &[IdleRestore],
    ) -> Result<Vec<Option<Inspection>>> {
        let mut checks = Vec::new();
        for worktree in &held.0 {
            let check =
                self.check_worktree_removal(daemon, worktree, removal.of_child(), stage, cancelled);
            checks.push(check.await?);
        }
        Ok(checks)
    }

    /// Runs each held worktree's pre-remove hook. The holder's resource
    /// permits are its own, which its own removal releases.
    pub(in crate::lifecycle) async fn run_held_removal_hooks(
        &self,
        daemon: &dyn Daemon,
        held: &HeldStages,
    ) -> Result<()> {
        for worktree in &held.0 {
            self.run_held_removal_hook(daemon, worktree).await?;
        }
        Ok(())
    }

    /// A checkpoint of each held worktree, with the holder's access to it.
    /// One whose directory an earlier attempt already deleted keeps the
    /// checkpoint that attempt's record kept, if any.
    pub(in crate::lifecycle) async fn keep_held_worktrees(
        &self,
        daemon: &dyn Daemon,
        held: &HeldStages,
    ) -> Result<Vec<KeptHeldWorktree>> {
        let mut kept = Vec::new();
        for worktree in &held.0 {
            if !worktree.present() {
                let workspace = worktree.workspace();
                let state = self.store.state();
                let id = &workspace.repository.worktree.id;
                kept.extend(crate::restore::records::kept_held(
                    &state,
                    &workspace.id,
                    id,
                ));
                continue;
            }
            let checkpoint = self.removal_checkpoint(daemon, worktree).await?;
            let access = self.held_access(worktree);
            let worktree = worktree.workspace();
            kept.push(KeptHeldWorktree {
                worktree: *crate::restore::records::kept_worktree(
                    &self.store.state(),
                    &worktree.repository.worktree,
                    checkpoint,
                )?,
                access,
            });
        }
        Ok(kept)
    }

    /// Stops the processes tied to each held worktree, after its hooks ran,
    /// so its final inspection and checkpoint include what they write.
    pub(in crate::lifecycle) async fn stop_held_processes(
        &self,
        daemon: &dyn Daemon,
        held: &HeldStages,
        removal: Removal<'_>,
    ) -> Result<()> {
        for worktree in &held.0 {
            let space = crate::model::Space::from(worktree.workspace().clone());
            let ties = worktree.ties(removal.of_child());
            (self.stop_removed_processes(daemon, &space, ties, worktree.common_dir())).await?;
        }
        Ok(())
    }

    /// Deletes each held worktree once its checkpoint in `kept` keeps its
    /// files, as `checks` last inspected it.
    pub(in crate::lifecycle) async fn delete_held_worktrees(
        &self,
        daemon: &dyn Daemon,
        held: &HeldStages,
        removal: Removal<'_>,
        checks: &[Option<Inspection>],
        kept: &[KeptHeldWorktree],
    ) -> Result<Vec<WorktreeRemoval>> {
        let mut removed = Vec::new();
        for (index, worktree) in held.0.iter().enumerate() {
            let check = checks.get(index).and_then(Option::as_ref);
            let id = &worktree.workspace().repository.worktree.id;
            let kept = (kept.iter())
                .find(|held| held.worktree.checkpoint.worktree_id == *id)
                .map(|held| &held.worktree);
            let deleted = self.delete_worktree(daemon, worktree, removal.of_child(), check, kept);
            removed.push(deleted.await?);
        }
        Ok(removed)
    }

    /// The holder's access to the worktree of `stage`, write unless it
    /// only reads it.
    fn held_access(&self, stage: &WorktreeStage) -> crate::model::Access {
        let workspace = stage.workspace();
        let state = self.store.state();
        (crate::accesses::records::accessors(&state, &workspace.repository.worktree.id).into_iter())
            .find(|access| access.space == workspace.id)
            .map_or(crate::model::Access::Write, |access| access.access)
    }
}
