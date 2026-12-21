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

#[derive(Default)]
pub struct HeldStages(Vec<WorktreeStage>);

impl HeldStages {
    pub fn into_stages(self) -> Vec<WorktreeStage> {
        self.0
    }

    pub fn recorded(&self, state: &State) -> Vec<WorktreeId> {
        (self.0.iter())
            .map(|stage| stage.workspace().repository.worktree.id.clone())
            .filter(|id| crate::worktree_removals::records::keeps(state, id))
            .collect()
    }
}

impl Spaces {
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

    /// The holder's resource permits are its own, which its own removal
    /// releases.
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

    /// Runs after the hooks, so the final inspection and checkpoint include
    /// what the processes write.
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
