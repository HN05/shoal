use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::Dropped;
use crate::daemon::Records;
use crate::follow_ups::{FollowUp, FollowUps, Notice};
use crate::forge::items::reference::ItemRef;
use crate::paths::StateFiles;
use anyhow::{Context as _, Result, ensure};
use shoal_daemon_base::claims;
use shoal_daemon_base::gates::Gate;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::hub::notices::ThreadChange;
use shoal_protocol::threads::CloseCause;
use shoal_store::{Read, Write};
use std::borrow::Cow;
use std::collections::HashSet;

use crate::accesses::Fate;
use crate::execution::recovery::{Saved, pending_except};
use crate::model::CleanupReason;
use crate::replicas::WorktreeCopy;
use shoal_ids::execution_ids::ExecutionId;

use super::Removal;
use super::worktree::WorktreeStage;
use crate::workspace::lifecycle::OnInterrupt;
use crate::workspace::reservation::Reservation;
use crate::{
    fsutil::off_runtime,
    model::{KeptWorktree, Space, Workspace},
    removal::IdleRestore,
    removing,
    state::WorkspaceState,
    time::UnixTime,
    {
        approvals::release_decided_by, events, notifications::AlertKind, spaces, threads,
        workspace_files,
    },
};
use crate::{
    stops::{StopPolicy, StopRequest},
    workspace::reservation::RemovalRules,
};

/// Held from before the removal checks the space until it deletes the record or
/// gives up. Meanwhile nothing else changes the space's lifecycle, restores its
/// agent or gives it new children.
pub struct SpaceReservation {
    pub space: Space,
    _removal: removing::Reservation,
    /// Held through its workspace's lifecycle state, which startup recovery
    /// reads.
    worktree: Option<Reservation>,
    kept: Option<Reservation>,
    held: Vec<HeldWorktree>,
}

pub struct HeldWorktree {
    pub workspace: Workspace,
    lifecycle: Reservation,
}

impl HeldWorktree {
    pub fn replaced(&self) -> WorkspaceState {
        self.lifecycle.previous()
    }
}

#[derive(Default)]
pub(super) struct KeptWorktrees {
    pub own: Option<KeptWorktree>,
    pub held: Vec<KeptWorktree>,
}

impl SpaceReservation {
    pub fn replaced(&self) -> Option<WorkspaceState> {
        (self.worktree.as_ref()).map(Reservation::previous)
    }

    /// Call once the removal deleted the space's record.
    pub fn finish(self) -> Option<Reservation> {
        if let Some(worktree) = self.worktree {
            worktree.end();
        }
        for held in self.held {
            held.lifecycle.end();
        }
        self.kept
    }

    pub fn held(&self) -> &[HeldWorktree] {
        &self.held
    }
}

impl Spaces {
    pub(super) async fn agent_saved(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cancelled: &[IdleRestore],
    ) -> Result<Option<CleanupReason>> {
        self.saved_agent(daemon, &space.id, cancelled).await
    }

    pub(super) async fn commands_saved(&self, id: &SpaceId) -> Result<bool> {
        Ok(!self.saved(id).await?.commands.is_empty())
    }

    /// An agent whose restore waits in the queue does not run.
    pub(super) async fn agent_runs(&self, id: &SpaceId, cancelled: &[IdleRestore]) -> Result<bool> {
        let running = (self.records.executions()).running_agents(&self.store.state(), id)?;
        Ok(running.iter().any(|execution| {
            !cancelled
                .iter()
                .any(|stopped| stopped.execution == *execution)
        }))
    }

    async fn saved_agent(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        cancelled: &[IdleRestore],
    ) -> Result<Option<CleanupReason>> {
        let idle = daemon.agents().idle_restores(id).await?;
        let underway = daemon.agents().restores_underway(id).await?;
        let saved = self.saved(id).await?;
        let excepted = |execution: &ExecutionId| {
            idle.contains(execution)
                || cancelled
                    .iter()
                    .any(|stopped| stopped.execution == *execution)
        };
        Ok(saved_reason(&saved, excepted, &underway))
    }

    pub(super) async fn agent_stopped_at(&self, id: &SpaceId) -> Result<Option<UnixTime>> {
        let id = id.to_owned();
        (self.store)
            .read(move |db| events::agent_stopped_at(db, &id))
            .await
    }

    pub async fn stop_space_agent(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        policy: StopPolicy,
        request: &StopRequest,
    ) -> Result<()> {
        daemon
            .stops()
            .stop_executions(&space.id, policy, request)
            .await
    }

    pub async fn reserve_space(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
    ) -> Result<SpaceReservation> {
        let reservation = self.reserve_removal(id, removal)?;
        (self.reserve_space_guarded(daemon, reservation, removal, |_| Ok(()))).await
    }

    /// Precedes every read of the removal, so no agent of the space registers
    /// and nothing opens below it while the removal goes on.
    pub(super) fn reserve_removal(
        &self,
        id: &SpaceId,
        removal: Removal<'_>,
    ) -> Result<removing::Reservation> {
        match removal.converts() {
            true => self.space_removals.reserve_converting(id),
            false => self.space_removals.reserve(id),
        }
    }

    pub(super) async fn reserve_space_guarded(
        &self,
        daemon: &dyn Daemon,
        reservation: removing::Reservation,
        removal: Removal<'_>,
        guard: impl FnOnce(&Read<'_>) -> Result<()> + Send + 'static,
    ) -> Result<SpaceReservation> {
        let id = reservation.space();
        self.store.read(|db| guard(db)).await?;
        // A hook of the space rechecks the reservation once it claims the
        // space's resources, so the removal is refused while a hook runs.
        claims::require_resources_free(&self.store.state(), id)?;
        let taking = self.worktrees_taken(id, removal)?;
        let space = self.space_by_id(id).await?;
        let own_id = space.worktree().map(|worktree| worktree.id.clone());
        let others: Vec<WorktreeId> = (taking.iter())
            .filter(|worktree| Some(*worktree) != own_id.as_ref())
            .cloned()
            .collect();
        let held = (self.reserve_held_worktrees(daemon, id, &others, removal)).await?;
        let own = (space.to_workspace())
            .filter(|workspace| taking.contains(&workspace.repository.worktree.id));
        let reserved = async {
            let worktree = match own {
                Some(workspace) => Some(self.reserve_worktree(daemon, &workspace, removal).await?),
                None => None,
            };
            let kept = match (space.to_workspace(), &worktree) {
                (Some(_), None) => Some(self.reserve_kept_worktree(id).await?),
                _ => None,
            };
            anyhow::Ok((worktree, kept))
        };
        let (worktree, kept) = match reserved.await {
            Ok(reserved) => reserved,
            Err(error) => {
                self.release_held_worktrees(held).await?;
                return Err(error);
            }
        };
        // Read again: the reservations keep the space as it is from here on.
        let space = (self.find_space(id).await?).context("the space was removed meanwhile")?;
        Ok(SpaceReservation {
            space,
            _removal: reservation,
            worktree,
            kept,
            held,
        })
    }

    pub(super) async fn reserve_held_worktrees(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        worktrees: &[WorktreeId],
        removal: Removal<'_>,
    ) -> Result<Vec<HeldWorktree>> {
        let mut held = Vec::new();
        for worktree in worktrees {
            let reserved = async {
                let workspace = self.workspace_in(id, worktree).await?;
                let removal = removal.of_child();
                let lifecycle = (self.reserve_worktree(daemon, &workspace, removal)).await?;
                // A worker's restore refuses a worktree held for its
                // removal, so one restored before the hold shows here.
                if let Err(error) = ensure_unworked(&self.store.state(), worktree) {
                    let error_text = workspace.error.clone();
                    self.release_lifecycle(lifecycle, error_text).await?;
                    return Err(error);
                }
                anyhow::Ok(HeldWorktree {
                    workspace,
                    lifecycle,
                })
            };
            match reserved.await {
                Ok(reserved) => held.push(reserved),
                Err(error) => {
                    self.release_held_worktrees(held).await?;
                    return Err(error);
                }
            }
        }
        Ok(held)
    }

    pub(super) async fn release_held_worktrees(&self, held: Vec<HeldWorktree>) -> Result<()> {
        for worktree in held {
            let error = worktree.workspace.error.clone();
            self.release_lifecycle(worktree.lifecycle, error).await?;
        }
        Ok(())
    }

    /// A conversion keeps the space, and its access to every worktree but the
    /// one its agent works in. Refuses to end here a space that lives on on
    /// another machine while its worktree stays, or that would take a worktree
    /// whose worker is gone, since the move carries neither.
    fn worktrees_taken(&self, id: &SpaceId, removal: Removal<'_>) -> Result<Vec<WorktreeId>> {
        let taken = self.taken_by_removal(id, !removal.converts());
        let state = self.store.state();
        if removal.takes_worktree_for_all() {
            return Ok(shoal_store::spaces::worktree_of(&state, id)
                .into_iter()
                .collect());
        }
        if removal.lives_on() {
            crate::accesses::records::refuse_moving_held(&state, id, &taken)?;
        }
        let own = shoal_store::spaces::worktree_of(&state, id);
        let reached = match removal.converts() {
            true => own.iter().cloned().collect(),
            false => crate::accesses::records::reached_by(&state, id),
        };
        let taking = crate::accesses::records::taken_by_step(&state, id, &taken, &reached);
        // A replica the move takes goes, as its home keeps the worktree.
        let strands = |worktree: &&WorktreeId| {
            Some(*worktree) != own.as_ref()
                && crate::replicas::records::copy_of(&state, worktree) == WorktreeCopy::Home
        };
        if removal.lives_on()
            && let Some(stranded) = taking.iter().find(strands)
        {
            anyhow::bail!(
                "{} holds the last access to worktree {stranded}, whose space is gone, and a move cannot take it along; restore that space or remove {} here",
                shoal_store::spaces::shown(&state, id),
                shoal_store::spaces::shown(&state, id)
            );
        }
        Ok(taking)
    }

    /// Whether the worktree the space works in stays when the space goes with
    /// those below it, since another space holds it.
    pub fn leaves_worktree(&self, id: &SpaceId) -> bool {
        let state = self.store.state();
        let taken = self.taken_by_removal(id, true);
        shoal_store::spaces::worktree_of(&state, id).is_some_and(|worktree| {
            crate::accesses::records::fate_of(&state, &worktree, &taken) == Some(Fate::Stays)
        })
    }

    fn taken_by_removal(&self, id: &SpaceId, below: bool) -> Vec<SpaceId> {
        let removing = |id: &SpaceId| self.space_removals.removes(id);
        crate::accesses::records::taken_with(&self.store.state(), id, removing, below)
    }

    /// Wait until the creation of the workspace's worktree ended, which no
    /// longer waits for a seed.
    pub(crate) async fn end_creation(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        let worktree = &workspace.repository.worktree.id;
        if self.claims.creating(worktree).await? {
            daemon.seeds().stop_seed_wait(&workspace.id);
        }
        self.claims.wait_for_creation(worktree).await
    }

    pub(super) async fn reserve_worktree(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        removal: Removal<'_>,
    ) -> Result<Reservation> {
        let manual = matches!(removal, Removal::Manual { .. });
        // A repository's removal holds its Git gate.
        let holds_git = matches!(
            removal,
            Removal::Manual {
                for_repository: Some(_),
                ..
            }
        );
        let (workspace, _creation_git) = if manual && !holds_git {
            let (workspace, git) = self.settle_removal_creation(daemon, workspace).await?;
            (Cow::Owned(workspace), git)
        } else {
            (Cow::Borrowed(workspace), None)
        };
        let rules = RemovalRules {
            unattended: removal.unattended(),
            allow_pending_rename: !off_runtime::try_exists(&workspace.path).await?,
            awaiting_setup: manual && workspace.state == WorkspaceState::Preparing,
            on_interrupt: OnInterrupt::Fail,
        };
        self.reserve_lifecycle_for_removal(&workspace, rules).await
    }

    async fn settle_removal_creation(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<(Workspace, Option<Gate>)> {
        let worktree = &workspace.repository.worktree.id;
        loop {
            self.end_creation(daemon, workspace).await?;
            let current = self.reread(workspace).await?;
            if !current.checkout.is_pending() {
                return Ok((current, None));
            }
            let git = self.gates.lock_git(current.repository_id()).await;
            if !self.claims.creating(worktree).await? {
                return Ok((self.reread(&current).await?, Some(git)));
            }
        }
    }

    pub async fn release_space(
        &self,
        reservation: SpaceReservation,
        unready: bool,
        unready_held: &[WorktreeId],
        cause: crate::model::EventCause,
        error: &anyhow::Error,
    ) -> Result<()> {
        let id = &reservation.space.id;
        for held in reservation.held {
            let previous = held.lifecycle.previous();
            let error = (unready_held.contains(&held.workspace.repository.worktree.id))
                .then(|| format!("{error:#}"));
            let state = match error {
                Some(_) => WorkspaceState::Failed,
                None => previous,
            };
            self.finish_lifecycle(held.lifecycle, state, error).await?;
        }
        if let Some(kept) = reservation.kept {
            let error =
                (reservation.space.to_workspace()).and_then(|workspace| workspace.error.clone());
            self.release_lifecycle(kept, error).await?;
        }
        let Some(lifecycle) = reservation.worktree else {
            return crate::events::record_retained(&self.store, id, cause, error).await;
        };
        let state = if unready {
            WorkspaceState::Failed
        } else {
            lifecycle.previous()
        };
        super::retained::retain_workspace(&self.store, id, lifecycle, state, cause, error).await
    }

    /// A conversion into a chat records the worktree instead, since the space
    /// lives on, also for a disposable space, so `shoal restore w12` gives it
    /// back. A disposable space keeps none of its own, nor does one whose
    /// worktree's directory is gone, since its agents stopped without saving
    /// anything to restore.
    pub(super) async fn keep_removal_record(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        removal: Removal<'_>,
        cause: crate::model::EventCause,
        (worktree, held): (Option<&WorktreeStage>, &super::worktree::HeldStages),
    ) -> Result<KeptWorktrees> {
        if removal.takes_worktree_for_all() {
            return self.keep_worked_worktree(daemon, &space.id, worktree).await;
        }
        let kept_held = self.keep_held_worktrees(daemon, held).await?;
        let named = held.recorded(&self.store.state());
        let own_gone = worktree.is_some_and(|stage| !stage.present());
        // A retry after an attempt that deleted the directory keeps the
        // record that attempt wrote, naming the worktrees the space held.
        if own_gone
            && !space.disposable
            && let Some(earlier) = self.keep_earlier_record(&space.id, named.clone()).await?
        {
            return Ok(KeptWorktrees {
                own: earlier.worktree.map(|kept| *kept),
                held: kept_held,
            });
        }
        let own = match space.disposable || own_gone {
            true => {
                (self.save_record_of_held(daemon, &space.id, named, cause)).await?;
                None
            }
            false => {
                let checkpoint = match worktree {
                    Some(stage) => Some(self.removal_checkpoint(daemon, stage).await?),
                    None => None,
                };
                let saved = self.save_removal_record(daemon, &space.id, (checkpoint, named), cause);
                saved.await?.worktree.map(|kept| *kept)
            }
        };
        Ok(KeptWorktrees {
            own,
            held: kept_held,
        })
    }

    async fn save_record_of_held(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        held: Vec<WorktreeId>,
        cause: crate::model::EventCause,
    ) -> Result<()> {
        if held.is_empty() {
            return Ok(());
        }
        (self.save_removal_record(daemon, id, (None, held), cause)).await?;
        self.drop_worked_in(id).await?;
        Ok(())
    }

    async fn keep_worked_worktree(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        worktree: Option<&WorktreeStage>,
    ) -> Result<KeptWorktrees> {
        let Some(stage) = worktree else {
            return Ok(KeptWorktrees::default());
        };
        let kept = self.keep_removed_worktree(daemon, stage, Some(id.to_owned()));
        Ok(KeptWorktrees {
            own: kept.await?,
            held: Vec::new(),
        })
    }

    pub async fn delete_space_record(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cause: crate::model::EventCause,
        end: RecordEnd,
    ) -> Result<()> {
        let expires_at = self.removed_files_expiry(daemon, space).await;
        let (id, records) = (space.id.to_owned(), self.records.clone());
        let times = (expires_at, UnixTime::now());
        let taken = self.taken_by_removal(&space.id, true);
        let deleted = (self.store)
            .write(move |tx| {
                let mut deleted = delete_record(tx, &*records, (&id, &taken), (cause, end), times)?;
                if end.tells_peers() {
                    let sequence = records.notices().notice_sequence(&tx.state(), &id);
                    let change = ThreadChange::Removed {
                        completion: sequence.completion,
                    };
                    let broadcast =
                        crate::opened_elsewhere::record_change(tx, &*records, &id, change)?;
                    deleted.follow_ups = deleted.follow_ups.and(broadcast);
                }
                Ok(deleted)
            })
            .await?;
        if let Err(error) = self.follow_up(daemon, deleted.follow_ups).await {
            crate::log!("follow-ups of removed {}: {error:#}", space.id);
        }
        (self.release_removed_assignees(daemon, space, deleted.assignees, &deleted.issues)).await;
        if let (Some(_), Some(repository)) = (space.worktree(), space.repository_id()) {
            self.release_carried(daemon, repository).await;
        }
        Ok(())
    }

    async fn release_removed_assignees(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        dropped: Vec<Dropped>,
        issues: &[ItemRef],
    ) {
        let mut warnings = daemon.assignees().release_assignees(dropped).await;
        match daemon
            .assignees()
            .settle_removed_agents(space, issues)
            .await
        {
            Ok(unsettled) => warnings.extend(unsettled),
            Err(error) => crate::log!(
                "agent assignees of removed {} not settled: {error:#}",
                &space.name
            ),
        }
        for warning in warnings {
            let kind = AlertKind::UnassignFailed;
            (self.notify(daemon, Notice::about(&space.name, &space.id, kind, warning))).await;
        }
    }

    pub async fn forget_removed_space(&self, daemon: &dyn Daemon, space: &Space) {
        daemon.agents().forget_reports(&space.id);
        if space.worktree().is_some() {
            self.forget_workspace(daemon, &space.id).await;
        }
        self.delete_session_logs(&space.id);
        // A converted workspace keeps its row, and with it what it saved.
        daemon.agents().forget_saved(&space.id).await;
    }

    pub async fn discard_removed_space(&self, daemon: &dyn Daemon, space: &Space) {
        daemon
            .places()
            .close_space_places(&space.id, &space.name)
            .await;
        self.delete_removed_tmp_dir(daemon, space).await;
        (self.delete_unrecorded_files(daemon, &space.clone().into())).await;
    }

    /// Logs a failure, since the removal already happened.
    async fn delete_removed_tmp_dir(&self, daemon: &dyn Daemon, space: &Space) {
        if let Err(error) = self.delete_tmp_dir(daemon, space).await {
            crate::log!(
                "temporary directory of {} not deleted: {error:#}",
                &space.name
            );
        }
    }

    /// The session files of its ACP agents outlive the record: the cleanup
    /// sweep deletes them.
    fn delete_session_logs(&self, id: &shoal_ids::space_ids::SpaceId) {
        let _ = std::fs::remove_dir_all(self.paths.space_state(id));
    }
}

/// How a space's record ends here, for the threads it takes part in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordEnd {
    /// Its threads close, and with `tell_peers` the threads of other
    /// machines hear of it.
    Removed { tell_peers: bool },
    /// It goes on on another machine, whose package took the threads
    /// numbered in it.
    LivesOn,
}

impl RecordEnd {
    fn tells_peers(self) -> bool {
        matches!(self, Self::Removed { tell_peers: true })
    }
}

struct Deleted {
    assignees: Vec<Dropped>,
    issues: Vec<ItemRef>,
    follow_ups: FollowUps,
}

pub(super) fn ensure_unworked(state: &shoal_store::State, worktree: &WorktreeId) -> Result<()> {
    if let Some(worker) = shoal_store::spaces::working_in(state, worktree).next() {
        anyhow::bail!(
            "{} works in worktree {worktree} again since its restore; remove again",
            shoal_store::spaces::shown(state, &worker.id)
        );
    }
    Ok(())
}

fn delete_record(
    tx: &Write<'_>,
    records: &dyn Records,
    (id, taken): (&SpaceId, &[SpaceId]),
    (cause, end): (crate::model::EventCause, RecordEnd),
    (expires_at, now): (UnixTime, UnixTime),
) -> Result<Deleted> {
    // No child may outlive its parent.
    ensure!(
        crate::tree::children(&tx.read(), id)?.is_empty(),
        "spaces were opened below it during removal; retaining it"
    );
    let (_, unblocking) = crate::progress::remove_blockers(tx, id, now)?;
    let removal = shoal_store::journal::removal(&tx.read(), id)?;
    events::record(tx, id, removal, cause, None)?;
    let notification = records.alerts().hand_alerts_to_user(tx, id)?;
    workspace_files::keep_removed(tx, id, expires_at)?;
    // In the same transaction, so no request is left with a removed decider.
    let released = release_decided_by(tx, id)?;
    let (assignees, issues) = records.links().remove_issue_links(&tx.state(), id)?;
    records.reviews().drop_pending_reviews(tx, id)?;
    let threads = match end {
        RecordEnd::Removed { .. } => {
            threads::close(tx, records.coordination(), id, CloseCause::Removal)?.1
        }
        RecordEnd::LivesOn => threads::carried::leave(tx, id)?,
    };
    let reached = crate::accesses::records::reached_by(&tx.state(), id);
    let reads_ended = crate::accesses::records::tell_of_going(tx, records, id, taken, &reached)?;
    ensure!(
        spaces::records::remove_taking(tx, id, taken)?,
        "the space was removed meanwhile"
    );
    let follow_ups = (unblocking.then(FollowUp::PassOnReleased(released)))
        .then(FollowUp::Coordination(threads))
        .and(reads_ended);
    let follow_ups = match notification {
        Some(_) => follow_ups.then(FollowUp::UserAlertsRecorded),
        None => follow_ups,
    };
    Ok(Deleted {
        assignees,
        issues,
        follow_ups,
    })
}

fn saved_reason(
    saved: &Saved,
    excepted: impl Fn(&ExecutionId) -> bool,
    underway: &HashSet<ExecutionId>,
) -> Option<CleanupReason> {
    if !pending_except(saved, &excepted) {
        return None;
    }
    let restores = pending_except(saved, |execution| {
        excepted(execution) || !underway.contains(execution)
    });
    Some(match restores {
        true => CleanupReason::Recovering,
        false => CleanupReason::AwaitsResume,
    })
}

#[cfg(test)]
mod tests;
