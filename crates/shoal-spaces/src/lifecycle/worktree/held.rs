//! The worktrees whose worker is gone that go with the removal of their
//! last holder: each removed as a parent's removal takes a child's, once a
//! checkpoint keeps its unsaved files, and kept by a worktree removal
//! record that the holder's removal record names.
use anyhow::Result;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::State;

use super::super::{Removal, Stage};
use super::removal::{WorktreeRemoval, WorktreeStage};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{KeptWorktree, Workspace};
use crate::removal::{IdleRestore, Inspection};
use crate::state::WorkspaceState;

/// The held worktrees one removal takes, as their stages found them.
#[derive(Default)]
pub struct HeldStages(Vec<WorktreeStage>);

impl HeldStages {
    pub fn into_stages(self) -> Vec<WorktreeStage> {
        self.0
    }

    /// The held worktrees a worktree removal record keeps, which the
    /// holder's removal record names.
    pub fn recorded(&self, state: &State) -> Vec<WorktreeId> {
        (self.0.iter())
            .map(|stage| stage.workspace().repository.worktree.id.clone())
            .filter(|id| crate::worktree_removals::records::keeps(state, id))
            .collect()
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

    /// Records each held worktree for its restore with its own removal
    /// record, as `shoal worktree rm` does, at a checkpoint of its HEAD and
    /// unsaved files, with every access to it. Returns the worktrees kept
    /// now; one whose directory an earlier attempt already deleted keeps the
    /// record that attempt wrote, if any.
    pub(in crate::lifecycle) async fn keep_held_worktrees(
        &self,
        daemon: &dyn Daemon,
        held: &HeldStages,
    ) -> Result<Vec<KeptWorktree>> {
        let mut kept = Vec::new();
        for stage in &held.0 {
            kept.extend(self.keep_removed_worktree(daemon, stage, None).await?);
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
        kept: &[KeptWorktree],
    ) -> Result<Vec<WorktreeRemoval>> {
        let mut removed = Vec::new();
        for (index, worktree) in held.0.iter().enumerate() {
            let check = checks.get(index).and_then(Option::as_ref);
            let id = &worktree.workspace().repository.worktree.id;
            let kept = (kept.iter()).find(|kept| kept.checkpoint.worktree_id == *id);
            let deleted = self.delete_worktree(daemon, worktree, removal.of_child(), check, kept);
            removed.push(deleted.await?);
        }
        Ok(removed)
    }
}
