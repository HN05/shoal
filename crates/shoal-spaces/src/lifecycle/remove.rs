//! Removing a space, whichever removes it: reserving it, checking it again
//! at each step, stopping its agent, removing the spaces below it, then its
//! worktree where it has one, and deleting its record.
use super::CompletedAncestor;
use super::refused::Refused;
use super::worktree::{WorktreeRemoval, WorktreeStage};
use super::{Removal, Stage};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::jobs::JobStop;
use crate::model::EventCause;
use crate::stops::{HandoverHold, StopRequest};
use crate::{
    model::{Completion, Space, SpaceRef, Workspace},
    process::DirectoryUsers,
    removal::{
        BranchOutcome, IdleRestore, Inspection, InspectionPolicy, RemovalResult, SpaceRemovalCheck,
        UnsavedWork,
    },
    state::WorkspaceState,
    {cleanup::Snapshot, space_processes::WorktreeTies},
};
use anyhow::{Context, Result, ensure};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_refs::CommitId;
use shoal_store::Read;
use std::collections::BTreeMap;

/// Refuses when the user confirmed `removal` without one of the spaces the
/// removal takes first.
fn ensure_confirmed(parent: &str, children: &[SpaceRef], removal: Removal<'_>) -> Result<()> {
    let Some(confirmed) = removal.confirmed_children() else {
        return Ok(());
    };
    let Some(late) = children.iter().find(|child| !confirmed.contains(&child.id)) else {
        return Ok(());
    };
    let joined = format!(
        "{} joined {parent} after the removal was confirmed; retaining both",
        late.name
    );
    Err(Refused(joined).into())
}

/// The spaces below a removal took, its own worktree's removal, and the
/// removals of the worktrees its record took as their last holder.
type Removed = (
    Vec<SpaceName>,
    Option<(WorktreeStage, WorktreeRemoval)>,
    Vec<(WorktreeStage, WorktreeRemoval)>,
);

pub struct SpaceRemoval {
    /// Each after those below it.
    pub children: Vec<SpaceName>,
    /// None for a space without a worktree.
    pub worktree: Option<WorktreeRemoval>,
}

impl SpaceRemoval {
    pub(super) fn workspace_result(self) -> Result<RemovalResult> {
        let worktree = self.worktree.context("the space has no worktree")?;
        Ok(worktree.with_children(self.children))
    }

    /// A space without a worktree had no branch to delete.
    pub fn result(self) -> RemovalResult {
        match self.worktree {
            Some(worktree) => worktree.with_children(self.children),
            None => RemovalResult {
                removed: true,
                branch: None,
                branch_outcome: BranchOutcome::NotAttempted,
                hook_error: None,
                children: self.children,
            },
        }
    }
}

impl Spaces {
    /// Takes the spaces below first, and deletes only the `unsaved` work the
    /// caller saw.
    pub async fn remove_selected(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        unsaved: UnsavedWork,
        inspection: InspectionPolicy,
    ) -> Result<RemovalResult> {
        let removal = Removal::Manual {
            unsaved: &unsaved,
            inspection,
            release_holds: true,
            taking: None,
            for_repository: false,
            moved: None,
            lives_on: false,
        };
        self.remove_requested(daemon, selector, removal).await
    }

    /// Ends a space that lives on on another machine. Takes only the spaces
    /// `taking` names before it: one that appears in it or below it
    /// meanwhile retains them all. Ending a move, it refuses at its last
    /// check, after the removal hooks, once a workspace differs from its
    /// checkpoint in `moved`, which the other machine imported.
    pub async fn remove_selected_taking(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        unsaved: UnsavedWork,
        inspection: InspectionPolicy,
        taking: &[SpaceId],
        moved: Option<&BTreeMap<SpaceId, CheckpointNumber>>,
    ) -> Result<RemovalResult> {
        let removal = Removal::Manual {
            unsaved: &unsaved,
            inspection,
            release_holds: true,
            taking: Some(taking),
            for_repository: false,
            moved,
            lives_on: true,
        };
        self.remove_requested(daemon, selector, removal).await
    }

    /// The repository's removal holds its Git gate and waited for the
    /// creations under way to end.
    pub async fn remove_for_repository(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<RemovalResult> {
        let removal = Removal::Manual {
            unsaved: &UnsavedWork::All,
            inspection: InspectionPolicy::GitOnly,
            release_holds: true,
            taking: None,
            for_repository: true,
            moved: None,
            lives_on: false,
        };
        Ok(self.remove_space(daemon, id, removal).await?.result())
    }

    /// Refuses while the space has holds, which are the user's and host
    /// apps'.
    pub async fn remove_unheld(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        unsaved: UnsavedWork,
        inspection: InspectionPolicy,
    ) -> Result<RemovalResult> {
        let removal = Removal::Manual {
            unsaved: &unsaved,
            inspection,
            release_holds: false,
            taking: None,
            for_repository: false,
            moved: None,
            lives_on: false,
        };
        self.remove_requested(daemon, selector, removal).await
    }

    /// The spaces it takes first, deepest first, and what removing its
    /// worktree would discard, with the changed files when
    /// `include_changes`.
    pub async fn check_manual_removal(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        include_changes: bool,
    ) -> Result<SpaceRemovalCheck> {
        let space = self.space(selector).await?;
        let worktree = match space.to_workspace() {
            Some(workspace) => Some(
                self.check_manual_worktree(daemon, &workspace, include_changes)
                    .await?,
            ),
            None => None,
        };
        let mut children = self.spaces_taken_with(&space.id).await?;
        children.reverse();
        // Those on other machines go first, each with the spaces below it.
        let elsewhere = daemon.hub().descendants_elsewhere(&space.id).await?;
        children.splice(0..0, elsewhere);
        let disposable_children = self.disposable_among(&children).await?;
        Ok(SpaceRemovalCheck {
            space,
            worktree,
            children,
            disposable_children,
        })
    }

    async fn disposable_among(&self, spaces: &[SpaceRef]) -> Result<Vec<SpaceId>> {
        let mut disposable = Vec::new();
        for space in spaces {
            if (self.find_space(&space.id).await?).is_some_and(|space| space.disposable) {
                disposable.push(space.id.clone());
            }
        }
        Ok(disposable)
    }

    /// Removes the space as the child of a removal of the space above it on
    /// another machine. Leaves the user's holds when `refuse_holds`, and
    /// takes only the spaces below it that `confirmed` names, when it names
    /// them.
    pub async fn remove_as_child(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        (cause, refuse_holds): (EventCause, bool),
        confirmed: Option<&[SpaceId]>,
    ) -> Result<RemovalResult> {
        let removal = Removal::Parent {
            cause,
            refuse_holds,
            confirmed,
            moved: None,
            lives_on: false,
            handovers: HandoverHold::Free,
        };
        self.remove_requested(daemon, selector, removal).await
    }

    async fn remove_requested(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        removal: Removal<'_>,
    ) -> Result<RemovalResult> {
        let space = self.space(selector).await?;
        Ok(self
            .remove_space(daemon, &space.id, removal)
            .await?
            .result())
    }

    /// Removes only once the grace period ends, except for disk space and
    /// the user's request. `Ok(false)` while it runs.
    pub async fn remove_unused(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        snapshot: Snapshot,
        cause: EventCause,
    ) -> Result<bool> {
        // Under the item claim link changes take, so no link appears while the
        // spaces below it go.
        let _claim = self.claims.space_items([&space.id]).await?;
        (self.remove_after_grace(daemon, space, Removal::Automatic { snapshot, cause })).await
    }

    pub async fn remove_merged(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        head: &CommitId,
    ) -> Result<bool> {
        let space = Space::from(self.workspace(selector).await?);
        self.remove_after_grace(
            daemon,
            &space,
            Removal::Merged {
                head: head.as_str(),
            },
        )
        .await
    }

    /// Removes only once the grace period ends. `Ok(false)` while it runs.
    pub async fn remove_completed(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        completion: &Completion,
        cause: EventCause,
    ) -> Result<bool> {
        let removal = Removal::Completed {
            head: completion.head.as_str(),
            integrated: completion.integrated,
            cause,
        };
        self.remove_after_grace(daemon, space, removal).await
    }

    /// Removes only once the grace period ends. `Ok(false)` while it runs.
    pub async fn remove_under_completed(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        ancestor: &CompletedAncestor,
    ) -> Result<bool> {
        // The sweep holds the item claims of the space and the ancestor. Hold
        // the ancestor's own spaces too: the spaces below it could leave it,
        // and the space with them, after the rechecks found it below the
        // ancestor.
        let _held = self.completed_owners.reserve(&ancestor.id)?;
        self.remove_after_grace(daemon, space, Removal::UnderCompleted { ancestor })
            .await
    }

    pub async fn remove_deleted(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<SpaceRemoval> {
        self.remove_space(daemon, id, Removal::Deleted).await
    }

    async fn remove_after_grace(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        removal: Removal<'_>,
    ) -> Result<bool> {
        if self.grace_running(daemon, space, removal).await? {
            return Ok(false);
        }
        self.remove_space(daemon, &space.id, removal)
            .await
            .map(|_| true)
    }

    /// The first attempt that passes removal's initial checks starts the
    /// grace period, so it never runs while the space could not go. A
    /// failing check fails the attempt: removal would check again, and pass
    /// without any grace period once the work had changed in between.
    async fn grace_running(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        removal: Removal<'_>,
    ) -> Result<bool> {
        if !removal.waits_for_grace() {
            return Ok(false);
        }
        self.check_space_removal(daemon, &space.id, removal, Stage::Initial, &[])
            .await?;
        if let Some(workspace) = space.to_workspace() {
            let checked = async {
                let baseline = self.inspection_baseline(daemon, &workspace).await?;
                (self.check_worktree(daemon, &workspace, removal, Stage::Initial, &[], &baseline))
                    .await
            };
            self.file_access
                .checked(&self.notifications, &workspace.path, checked)
                .await?;
        }
        let grace = daemon
            .settings()
            .space_settings(space)
            .await?
            .cleanup
            .grace();
        let cleanup_at = self.claim_grace(&space.id, grace).await?;
        Ok(crate::time::UnixTime::now() < cleanup_at)
    }

    /// Reserves the space so nothing restores or changes it meanwhile, and
    /// gives the reservation up on failure.
    pub async fn remove_space(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
    ) -> Result<SpaceRemoval> {
        self.remove_space_checked(daemon, id, removal, |_| Ok(()))
            .await
    }

    /// [`Self::remove_space`], refused unless `guard` passes in a read made
    /// once the space is reserved, before anything else: what the guard
    /// reads then stays as it was while the removal goes on.
    pub async fn remove_space_guarded(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
        guard: impl FnOnce(&Read<'_>) -> Result<()> + Send + 'static,
    ) -> Result<SpaceRemoval> {
        (self.remove_space_with(daemon, id, removal, guard, |_| Ok(()))).await
    }

    /// Calls `checked` with the reserved space once it passes removal's
    /// first checks, before the removal changes anything. Its failure fails
    /// the removal.
    pub(super) async fn remove_space_checked(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
        checked: impl FnOnce(&Space) -> Result<()> + Send,
    ) -> Result<SpaceRemoval> {
        (self.remove_space_with(daemon, id, removal, |_| Ok(()), checked)).await
    }

    /// A refusal, from its reservation's guard to its last check, ends a
    /// started removal of the space.
    async fn remove_space_with(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
        guard: impl FnOnce(&Read<'_>) -> Result<()> + Send + 'static,
        checked: impl FnOnce(&Space) -> Result<()> + Send,
    ) -> Result<SpaceRemoval> {
        // Boxed: the attempt's futures would otherwise sit on the stack of
        // the removal of each space above.
        let removed = Box::pin(self.reserve_and_remove(daemon, id, removal, guard, checked));
        let removed = removed.await;
        self.end_on_refusal(id, removal, removed).await
    }

    async fn reserve_and_remove(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
        guard: impl FnOnce(&Read<'_>) -> Result<()> + Send + 'static,
        checked: impl FnOnce(&Space) -> Result<()> + Send,
    ) -> Result<SpaceRemoval> {
        let reservation = (self.reserve_space_guarded(daemon, id, removal, guard)).await?;
        let space = reservation.space.clone();
        let replaced = reservation.replaced();
        let held: Vec<(Workspace, WorkspaceState)> = (reservation.held().iter())
            .map(|held| (held.workspace.clone(), held.replaced()))
            .collect();
        // Boxed: its steps' futures would otherwise sit on the stack of the
        // removal of each space above.
        let removed =
            Box::pin(self.remove_reserved(daemon, &space, removal, (replaced, &held), checked));
        match removed.await {
            Ok((children, worktree, held_removed)) => {
                // The chat a conversion makes keeps the space's places,
                // where its agent carries on, its temporary directory and its
                // attached files.
                if !removal.converts() {
                    self.discard_removed_space(daemon, &space).await;
                }
                self.forget_removed_space(daemon, &space).await;
                let worktree = match worktree {
                    Some((stage, removed)) => {
                        Some(self.complete_worktree_removal(daemon, stage, removed).await)
                    }
                    None => space
                        .to_workspace()
                        .map(|kept| WorktreeRemoval::kept(&kept)),
                };
                for (stage, removed) in held_removed {
                    self.complete_worktree_removal(daemon, stage, removed).await;
                }
                if let Some(kept) = reservation.finish() {
                    let error = space
                        .to_workspace()
                        .and_then(|workspace| workspace.error.clone());
                    self.release_lifecycle(kept, error).await?;
                }
                Ok(SpaceRemoval { children, worktree })
            }
            Err(error) => {
                let (unready, error) = match (space.to_workspace(), replaced) {
                    (Some(workspace), Some(replaced)) => {
                        let failed =
                            self.failed_worktree_removal(&workspace, replaced, removal, error);
                        let failed = failed.await;
                        if removal.takes_worktree_for_all() {
                            self.forget_record_of_kept_worktree(&workspace).await;
                        }
                        failed
                    }
                    (_, _) => (false, error),
                };
                let (unready_held, error) = self.failed_held_removals(&held, removal, error).await;
                let release = self.release_space(
                    reservation,
                    unready,
                    &unready_held,
                    removal.cause(),
                    &error,
                );
                release.await?;
                Err(error)
            }
        }
    }

    /// Checks, stops the agent and commands, checks again, removes the spaces
    /// below, here and on other machines, then once a last check passes
    /// keeps the removal record, removes the worktree and deletes the
    /// space's record, or for a conversion replaces it with the chat's.
    /// Checking again after the reservation keeps a space restored
    /// meanwhile from going by an unattended removal. `checked`
    /// learns that the first checks passed. `replaced` is the lifecycle
    /// state the reservation replaced, and `held` each worktree whose worker
    /// is gone that goes with the space's record, with the state its
    /// reservation replaced.
    async fn remove_reserved(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        removal: Removal<'_>,
        (replaced, held): (Option<WorkspaceState>, &[(Workspace, WorkspaceState)]),
        checked: impl FnOnce(&Space) -> Result<()>,
    ) -> Result<Removed> {
        // Without a reservation, the worktree stays for the spaces that hold
        // it.
        let worktree = match (space.to_workspace(), replaced) {
            (Some(workspace), Some(replaced)) => Some(
                self.begin_worktree_removal(daemon, &workspace, replaced, removal)
                    .await?,
            ),
            _ => None,
        };
        let held = self.begin_held_removals(daemon, held, removal).await?;
        let id = &space.id;
        let cause = (worktree.as_ref()).map_or(removal.cause(), |stage| stage.cause(removal));
        // A conversion's own event records what became of the space.
        if !removal.converts() {
            crate::events::record_removal_start(&self.store, id, cause).await?;
        }
        let initial = (self.check_space_and_worktree(
            daemon,
            id,
            removal,
            Stage::Initial,
            worktree.as_ref(),
            &[],
        ))
        .await?;
        (self.check_held_removals(daemon, &held, removal, Stage::Initial, &[])).await?;
        self.begin_removal_attempt(id, removal, cause).await?;
        checked(space)?;
        // Stopping cancels the restores of idle agents that wrappers wait to
        // carry out, which exit on their own, and the others go with the
        // space. The removal record keeps the agents.
        let cancelled = initial.map(|check| check.idle_restores).unwrap_or_default();
        self.stop_for_removal(daemon, space, removal, worktree.as_ref())
            .await?;
        self.check_space_and_worktree(
            daemon,
            id,
            removal,
            Stage::AfterStop,
            worktree.as_ref(),
            &cancelled,
        )
        .await?;
        (self.check_held_removals(daemon, &held, removal, Stage::AfterStop, &cancelled)).await?;
        let below = self.taken_with(id, removal).await?;
        let mut children = self
            .remove_children(daemon, &space.name, below, removal)
            .await?;
        if let Some(elsewhere) = removal.below_elsewhere() {
            children.extend(
                daemon
                    .relay()
                    .remove_children_elsewhere(id, elsewhere)
                    .await?,
            );
        }
        match (&worktree, space.to_workspace()) {
            (Some(worktree), _) => self.run_removal_hooks(daemon, worktree).await?,
            (None, Some(kept)) => self.release_kept_worktree(daemon, &kept).await?,
            (None, None) => {}
        }
        self.run_held_removal_hooks(daemon, &held).await?;
        // After the hooks, so the final inspection and the checkpoint
        // include the files these processes write as they stop.
        let ties = (worktree.as_ref()).map_or(WorktreeTies::None, |stage| stage.ties(removal));
        let common_dir = worktree.as_ref().and_then(WorktreeStage::common_dir);
        self.stop_removed_processes(daemon, space, ties, common_dir)
            .await?;
        self.stop_held_processes(daemon, &held, removal).await?;
        let last = self
            .check_space_and_worktree(
                daemon,
                id,
                removal,
                Stage::Final,
                worktree.as_ref(),
                &cancelled,
            )
            .await?;
        let held_checks =
            (self.check_held_removals(daemon, &held, removal, Stage::Final, &cancelled)).await?;
        // After its agents stopped, before the record goes with what usage
        // keeps of the space's sessions.
        if !removal.converts() {
            daemon.usage().record_before_removal(id).await;
        }
        let stages = (worktree.as_ref(), &held);
        let record = (self.keep_removal_record(daemon, space, removal, cause, stages)).await?;
        self.save_removal_completion(space, removal.ends_space(), last.as_ref())
            .await?;
        let worktree = match worktree {
            Some(stage) => {
                let kept = record.own.as_ref();
                let removed = self
                    .delete_worktree(daemon, &stage, removal, last.as_ref(), kept)
                    .await?;
                Some((stage, removed))
            }
            None => None,
        };
        let held_removed =
            (self.delete_held_worktrees(daemon, &held, removal, &held_checks, &record.held))
                .await?;
        self.end_space_record(daemon, space, removal, cause).await?;
        let held = (held.into_stages().into_iter()).zip(held_removed).collect();
        Ok((children, worktree, held))
    }

    /// Whether each worktree of `held` can no longer be ready after the
    /// removal failed with `error`, as [`Self::failed_worktree_removal`]
    /// says, forgetting the record of each whose directory is still there.
    /// Returns those that cannot, and `error`.
    async fn failed_held_removals(
        &self,
        held: &[(Workspace, WorkspaceState)],
        removal: Removal<'_>,
        mut error: anyhow::Error,
    ) -> (Vec<WorktreeId>, anyhow::Error) {
        let mut unready = Vec::new();
        for (workspace, replaced) in held {
            let failed =
                self.failed_worktree_removal(workspace, *replaced, removal.of_child(), error);
            let (lost, failed) = failed.await;
            self.forget_record_of_kept_worktree(workspace).await;
            error = failed;
            if lost {
                unready.push(workspace.repository.worktree.id.clone());
            }
        }
        (unready, error)
    }

    pub(super) async fn save_removal_completion(
        &self,
        space: &Space,
        ends: bool,
        inspection: Option<&Inspection>,
    ) -> Result<()> {
        let id = space.id.clone();
        let previous = shoal_store::removed_spaces::completed(&self.store.state(), &id);
        let completed = if ends {
            match self.done_at_head(space).await {
                Ok(done) => done,
                Err(_) => {
                    previous
                        && space.worktree().is_some()
                        && inspection.is_none_or(|check| check.disowned)
                }
            }
        } else {
            false
        };
        if previous == completed {
            return Ok(());
        }
        self.store
            .write(move |tx| {
                crate::restore::records::set_completion(tx, &id, completed);
                Ok(())
            })
            .await
    }

    /// A conversion replaces the record with the one of the kind it becomes.
    async fn end_space_record(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        removal: Removal<'_>,
        cause: EventCause,
    ) -> Result<()> {
        let id = &space.id;
        if let Removal::Converted { to } = removal {
            let follow_ups = self.commit_conversion(id, to).await?;
            if removal.takes_worktree_for_all() {
                self.tell_worktree_removed(daemon, space).await;
            }
            return self.follow_up(daemon, follow_ups).await;
        }
        // Read while the space's record keeps whether an agent started in
        // it before its restore here.
        let tells = removal.ends_space() && !self.wrote_nothing_elsewhere(space).await;
        self.delete_space_record(daemon, space, cause).await?;
        if tells {
            self.tell_removed(daemon, space).await;
        }
        Ok(())
    }

    /// Those below it; none for a conversion, which keeps them.
    async fn taken_with(&self, id: &SpaceId, removal: Removal<'_>) -> Result<Vec<SpaceRef>> {
        match removal.converts() {
            true => Ok(Vec::new()),
            false => self.taken_first(id).await,
        }
    }

    /// Also stops what else runs in its worktree. Keeps the agent for the
    /// removal record, unless its worktree's directory is gone. A CI job
    /// the space runs ends through its forge before its runner stops.
    async fn stop_for_removal(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        removal: Removal<'_>,
        worktree: Option<&WorktreeStage>,
    ) -> Result<()> {
        (daemon.runner())
            .cancel_job_before_stopping(&space.id, JobStop::Removal)
            .await;
        let request = match worktree {
            Some(worktree) => worktree.stop_request(),
            None => StopRequest::restorable_removal(),
        }
        .within(removal.handover_hold());
        let request = match removal.keeps_agents_place() {
            true => request.keeping_place(),
            false => request,
        };
        (self.stop_space_agent(daemon, space, removal.stop_policy(), &request)).await
    }

    /// Disregards the `cancelled` restores, which the caller already
    /// stopped. Returns the worktree's inspection the removal proceeds with.
    async fn check_space_and_worktree(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
        stage: Stage,
        worktree: Option<&WorktreeStage>,
        cancelled: &[IdleRestore],
    ) -> Result<Option<Inspection>> {
        self.check_space_removal(daemon, id, removal, stage, cancelled)
            .await?;
        match worktree {
            Some(worktree) => {
                (self.check_worktree_removal(daemon, worktree, removal, stage, cancelled)).await
            }
            None => Ok(None),
        }
    }

    /// Refuses an unattended removal while something keeps the space. Refuses
    /// any while processes of its stopped agent run on, or, first, while a
    /// space below it is in a stalled directory a sweep skips. Refuses
    /// automatic cleanup once the space changed from its snapshot,
    /// completion cleanup once the completion changed, and an ancestor's
    /// completion while spaces remain below, which go first under the same
    /// completion, or once that completion no longer takes it.
    async fn check_space_removal(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
        stage: Stage,
        cancelled: &[IdleRestore],
    ) -> Result<()> {
        let space = (self.find_space(id).await?).context("the space was removed meanwhile")?;
        // The reservation refuses new threads and PR proposals, so this
        // covers those made after the sweep's own check.
        if removal.unattended()
            && let Some(retention) = self.keep_reason(daemon, id).await?
        {
            return Err(Refused(format!("{retention}; retaining the space")).into());
        }
        // Automatic cleanup takes only spaces whose agent stopped, so one
        // restored since its snapshot goes on running.
        if matches!(removal, Removal::Automatic { .. }) && self.agent_runs(id, cancelled).await? {
            return Err(Refused("its agent runs again; retaining the space".into()).into());
        }
        if matches!(stage, Stage::Initial) {
            let below = self.taken_with(id, removal).await?;
            ensure_confirmed(&space.name, &below, removal)?;
            self.ensure_none_stalled_below(below, removal).await?;
        }
        // Only a worktree runs removal hooks.
        let when = match (stage, space.worktree()) {
            (Stage::Final, None) => "while the spaces below it went",
            _ => stage.change(),
        };
        let changed = || Refused(format!("space changed {when}"));
        match (removal, stage) {
            // Later stages compare against the sweep's snapshot, so they
            // also cover changes made before removal started.
            (Removal::Automatic { .. }, Stage::Initial) => {}
            (Removal::Automatic { snapshot, .. }, Stage::AfterStop) => {
                let users = DirectoryUsers::default();
                let signals =
                    (self.candidate_signals(daemon, &space, snapshot.rule, cancelled, &users))
                        .await?;
                ensure!(signals == Some(snapshot.signals), changed());
            }
            // The tree is compared only at the last stage: change times only
            // move forward, so that also covers changes made before it.
            (Removal::Automatic { snapshot, .. }, Stage::Final) => {
                let users = DirectoryUsers::default();
                let now =
                    (self.candidate_snapshot(daemon, &space, snapshot.rule, cancelled, &users))
                        .await?;
                ensure!(now == Some(snapshot), changed());
            }
            (Removal::Completed { head, .. }, _) => ensure!(
                (self.completion(id).await?)
                    .is_some_and(|completion| completion.cleanup && completion.head == head),
                Refused(
                    "the completion was withdrawn or changed since; retaining the space".into()
                )
            ),
            (Removal::UnderCompleted { ancestor }, _) => {
                ensure!(
                    self.children(id).await?.is_empty(),
                    Refused("spaces below it remain; retaining it until they go".into())
                );
                // The space may have been moved below another since; the
                // reservation keeps it where it is from here on.
                let nearest = self.completed_ancestor(id).await?;
                ensure!(
                    nearest.is_some_and(|nearest| nearest.id == ancestor.id),
                    Refused(format!(
                        "{} withdrew its completion, changed or no longer has the space below it; retaining it",
                        ancestor.name
                    ))
                );
            }
            (
                Removal::Manual { .. }
                | Removal::Merged { .. }
                | Removal::Deleted
                | Removal::Parent { .. }
                | Removal::Retried { .. }
                | Removal::Converted { .. }
                | Removal::ForAll,
                _,
            ) => {}
        }
        Ok(())
    }

    /// Only for a removal that [skips stalled](Removal::skips_stalled)
    /// spaces: refuses while a space below has a worktree in a directory
    /// whose file access stalled. The sweep's own pass of that space
    /// rechecks it.
    async fn ensure_none_stalled_below(
        &self,
        children: Vec<SpaceRef>,
        removal: Removal<'_>,
    ) -> Result<()> {
        if !removal.skips_stalled() {
            return Ok(());
        }
        let mut pending = children;
        while let Some(child) = pending.pop() {
            // A space without a worktree has no directory of its own; those
            // below it may.
            if let Some(space) = self.find_space(&child.id).await?
                && let Some(workspace) = space.to_workspace()
            {
                self.ensure_worktree_answers(&workspace)?;
            }
            pending.extend(self.taken_first(&child.id).await?);
        }
        Ok(())
    }

    /// Removes each after those below it and returns their names in that
    /// order. The first that fails stops the rest and retains the parent, so
    /// no space outlives its parent. Each reservation refuses children below
    /// its space, so none appears in one whose children were listed.
    async fn remove_children(
        &self,
        daemon: &dyn Daemon,
        parent: &str,
        children: Vec<SpaceRef>,
        removal: Removal<'_>,
    ) -> Result<Vec<SpaceName>> {
        ensure_confirmed(parent, &children, removal)?;
        let mut removed = Vec::new();
        for child in children {
            // One gone meanwhile leaves nothing to take.
            if self.find_space(&child.id).await?.is_none() {
                continue;
            }
            let below = Box::pin(self.remove_space(daemon, &child.id, removal.of_child()))
                .await
                .map(|removed| removed.children)
                .with_context(|| {
                    format!("{} below it was retained, so {parent} is too", child.name)
                })?;
            removed.extend(below);
            if removal.announces_children() {
                let cleanup = crate::spaces::removal_notices::Cleanup::Parent(parent);
                self.announce_removal(daemon, &child, cleanup, &Ok(()))
                    .await?;
            }
            removed.push(child.name);
        }
        Ok(removed)
    }
}
