//! What cleanup and removal do to every space: its agent, its reservation,
//! its removal record and its record.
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
use shoal_protocol::threads::CloseCause;
use shoal_store::{Read, Write};
use std::borrow::Cow;
use std::collections::HashSet;

use crate::execution::recovery::{Saved, pending_except};
use crate::model::CleanupReason;
use shoal_ids::execution_ids::ExecutionId;

use super::Removal;
use super::worktree::WorktreeStage;
use crate::workspace::reservation::Reservation;
use crate::{
    fsutil::off_runtime,
    model::{KeptWorktree, Space, Workspace},
    removal::IdleRestore,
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

/// A space a removal holds, from before it checks the space until it deletes
/// the record or gives up. Meanwhile nothing else changes the space's
/// lifecycle, restores its agent or gives it new children.
pub struct SpaceReservation<'a> {
    pub space: Space,
    _removal: crate::removing::Reservation<'a>,
    /// The worktree's, held through its workspace's lifecycle state, which
    /// startup recovery reads. Deleting the workspace's record ends it, and
    /// a removal that fails finishes it.
    worktree: Option<Reservation>,
    /// The worktree the space works in, which stays for the spaces that
    /// hold it, held as stopping so nothing new, such as a lease, starts
    /// there for the leaving space. The removal's end returns it.
    kept: Option<Reservation>,
    /// The worktrees whose worker is gone that go with the space as their
    /// last holder, each as the space acts in it, held for its removal.
    held: Vec<HeldWorktree>,
}

/// A worktree whose worker is gone that goes with its last holder's
/// removal record, held for its removal.
pub struct HeldWorktree {
    pub workspace: Workspace,
    lifecycle: Reservation,
}

impl HeldWorktree {
    /// The state its reservation replaced.
    pub fn replaced(&self) -> WorkspaceState {
        self.lifecycle.previous()
    }
}

/// What the removal records keep of the worktrees a removal deletes: the
/// space's own, which its removal record keeps, and those it held, each of
/// which a worktree removal record keeps.
#[derive(Default)]
pub(super) struct KeptWorktrees {
    pub own: Option<KeptWorktree>,
    pub held: Vec<KeptWorktree>,
}

impl SpaceReservation<'_> {
    /// None for a space without a worktree.
    pub fn replaced(&self) -> Option<WorkspaceState> {
        (self.worktree.as_ref()).map(Reservation::previous)
    }

    /// Call once the removal deleted the space's record. Returns the
    /// reservation of a worktree that stays, for the caller to release.
    pub fn finish(self) -> Option<Reservation> {
        if let Some(worktree) = self.worktree {
            worktree.end();
        }
        for held in self.held {
            held.lifecycle.end();
        }
        self.kept
    }

    /// The worktrees whose worker is gone that go with the space.
    pub fn held(&self) -> &[HeldWorktree] {
        &self.held
    }
}

impl Spaces {
    /// What keeps the space for a stopped agent of its own that waits to
    /// restore, as [`saved_reason`] says, leaving out the restores of idle
    /// agents, which their wrappers wait to carry out, and the `cancelled`
    /// ones a removal stopped.
    pub(super) async fn agent_saved(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cancelled: &[IdleRestore],
    ) -> Result<Option<CleanupReason>> {
        self.saved_agent(daemon, &space.id, cancelled).await
    }

    /// Whether the space saved stopped commands for `shoal resume`, which
    /// its files keep and the store does not record.
    pub(super) async fn commands_saved(&self, id: &SpaceId) -> Result<bool> {
        Ok(!self.saved(id).await?.commands.is_empty())
    }

    /// Leaves out the `cancelled` agents a removal stopped. An agent whose
    /// restore waits in the queue does not run.
    pub(super) async fn agent_runs(&self, id: &SpaceId, cancelled: &[IdleRestore]) -> Result<bool> {
        let running = (self.records.executions()).running_agents(&self.store.state(), id)?;
        Ok(running.iter().any(|execution| {
            !cancelled
                .iter()
                .any(|stopped| stopped.execution == *execution)
        }))
    }

    /// Leaves out the restores of idle agents, which their wrappers wait to
    /// carry out, and the `cancelled` ones a removal stopped.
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

    /// A workspace's agent's stops count among its recorded activity.
    pub(super) async fn agent_stopped_at(&self, id: &SpaceId) -> Result<Option<UnixTime>> {
        let id = id.to_owned();
        (self.store)
            .read(move |db| events::agent_stopped_at(db, &id))
            .await
    }

    /// Refuses while any of them runs on.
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

    /// Reserves the worktree too, where the space has one.
    pub async fn reserve_space(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
    ) -> Result<SpaceReservation<'_>> {
        (self.reserve_space_guarded(daemon, id, removal, |_| Ok(()))).await
    }

    /// [`Self::reserve_space`], refused unless `guard` passes in a read made
    /// once the reservation holds, before anything else changes.
    pub(super) async fn reserve_space_guarded(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        removal: Removal<'_>,
        guard: impl FnOnce(&Read<'_>) -> Result<()> + Send + 'static,
    ) -> Result<SpaceReservation<'_>> {
        // Reserve first, so no agent of it registers and nothing opens below
        // it while the removal goes on.
        let reservation = match removal.converts() {
            true => self.space_removals.reserve_converting(id)?,
            false => self.space_removals.reserve(id)?,
        };
        self.store.read(|db| guard(db)).await?;
        // A hook of the space rechecks the reservation once it claims the
        // space's resources, so the removal is refused while a hook runs.
        claims::require_resources_free(&self.store.state(), id)?;
        ensure!(
            !removal.refuses_holds() || !self.user_holds(id),
            "the space has holds, which are the user's; ask the user to remove it"
        );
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
                (Some(_), None) => {
                    Some(self.reserve_lifecycle(id, WorkspaceState::Stopping).await?)
                }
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

    /// Holds each worktree of `worktrees`, whose worker is gone, for its
    /// removal with the record of `id`, as `id` acts in it. One that cannot
    /// be held, or whose worker's restore came first, returns those held
    /// before it and refuses the removal.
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

    /// Returns each of `held` to the state its reservation replaced, as a
    /// removal that stopped before it began does.
    pub(super) async fn release_held_worktrees(&self, held: Vec<HeldWorktree>) -> Result<()> {
        for worktree in held {
            let error = worktree.workspace.error.clone();
            self.release_lifecycle(worktree.lifecycle, error).await?;
        }
        Ok(())
    }

    /// The worktrees that go with the removal record of `id`: the one its
    /// agent works in, unless a space the removal leaves holds it, and
    /// those whose worker is gone that it holds last. A conversion keeps
    /// the space, and its access to every worktree but the one its agent
    /// works in, which a conversion to a chat takes for every space. Refuses to end here a space that lives on on another
    /// machine while its worktree stays, or that would take a worktree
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
        if removal.lives_on()
            && let Some(stranded) = taking
                .iter()
                .find(|worktree| Some(*worktree) != own.as_ref())
        {
            anyhow::bail!(
                "{} holds the last access to worktree {stranded}, whose space is gone, and a move cannot take it along; restore that space or remove {} here",
                shoal_store::spaces::shown(&state, id),
                shoal_store::spaces::shown(&state, id)
            );
        }
        Ok(taking)
    }

    /// The spaces the removal of `id` takes: with `below`, every space
    /// below the topmost ancestor whose removal takes it, else `id`.
    fn taken_by_removal(&self, id: &SpaceId, below: bool) -> Vec<SpaceId> {
        let removing = |id: &SpaceId| self.space_removals.takes_below(id);
        crate::accesses::records::taken_with(&self.store.state(), id, removing, below)
    }

    /// End the seed wait of the creation of `workspace`'s worktree, while
    /// one runs, which the removal would otherwise wait for.
    async fn end_creation_seed_wait(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        let worktree = workspace.repository.worktree.id.as_str();
        if (self.claims)
            .is_claimed(claims::ClaimKind::Creation, worktree)
            .await?
        {
            daemon.seeds().stop_seed_wait(&workspace.id);
        }
        Ok(())
    }

    /// Repository removal already holds the Git gate and has drained creations.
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
                for_repository: true,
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
        };
        self.reserve_lifecycle_for_removal(&workspace, rules).await
    }

    /// Wait for the creation of `workspace`, ending its seed wait first so
    /// that the creation finishes without the seed.
    async fn settle_removal_creation(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<(Workspace, Option<Gate>)> {
        self.end_creation_seed_wait(daemon, workspace).await?;
        self.claims
            .wait_for_creation(&workspace.repository.worktree.id)
            .await?;
        let workspace = self.reread(workspace).await?;
        if !workspace.checkout.is_pending() {
            return Ok((workspace, None));
        }
        let git = self.gates.lock_git(workspace.repository_id()).await;
        self.claims
            .wait_for_creation(&workspace.repository.worktree.id)
            .await?;
        let workspace = self.reread(&workspace).await?;
        Ok((workspace, Some(git)))
    }

    /// `cause` goes to the space's journal. A worktree returns to the
    /// lifecycle state it had, or to failed once it can no longer be ready.
    pub async fn release_space(
        &self,
        reservation: SpaceReservation<'_>,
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

    /// Records the space for `shoal restore` before its worktree's files go,
    /// with a checkpoint of the worktree where it has one. A conversion into
    /// a chat records the worktree instead, since the space lives on, also
    /// for a disposable space, so `shoal restore w12` gives it back. A
    /// disposable space keeps none of its own, nor does one whose worktree's
    /// directory is gone, since its agents stopped without saving anything
    /// to restore.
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
        // A disposable space keeps nothing of its own, nor does a space
        // whose worktree's directory is gone, but the worktrees it held keep
        // their work.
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

    /// Records the space `id` without a worktree of its own, naming the
    /// `held` worktrees, while there are any.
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

    /// Records the worktree `id` works in, at `worktree`, for its restore
    /// with `id` working there, at a checkpoint of its HEAD and unsaved
    /// files. One whose directory an earlier attempt already deleted keeps
    /// the record that attempt wrote, if any.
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

    /// Gives the user what only the space kept: the approval requests it had
    /// not decided, the messages it had not read, and its attached files,
    /// which stay for the retention period. Its open threads close, telling
    /// their openers. The forge assignments and carried commits only its
    /// record kept go too.
    pub async fn delete_space_record(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cause: crate::model::EventCause,
    ) -> Result<()> {
        let expires_at = self.removed_files_expiry(daemon, space).await;
        let (id, records) = (space.id.to_owned(), self.records.clone());
        let times = (expires_at, UnixTime::now());
        let taken = self.taken_by_removal(&space.id, true);
        let deleted = (self.store)
            .write(move |tx| delete_record(tx, &*records, (&id, &taken), cause, times))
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

    /// Takes back the user's logins `dropped` names, and the agent account on
    /// `issues` once no agent here works them. Each failure notifies.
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

    /// Runs once the record is deleted or, for a workspace, converted.
    /// Forgets what its agents saved, their session logs, and a workspace's
    /// state.
    pub async fn forget_removed_space(&self, daemon: &dyn Daemon, space: &Space) {
        daemon.agents().forget_reports(&space.id);
        if space.worktree().is_some() {
            self.forget_workspace(daemon, &space.id).await;
        }
        self.delete_session_logs(&space.id);
        // A converted workspace keeps its row, and with it what it saved.
        daemon.agents().forget_saved(&space.id).await;
    }

    /// Discards what a chat the space converts into would keep: its places,
    /// its temporary directory and its attached files.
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

    /// Recovery records and session logs are run data the deleted record
    /// owned. The session files of its ACP agents outlive the record: the
    /// cleanup sweep deletes them.
    fn delete_session_logs(&self, id: &shoal_ids::space_ids::SpaceId) {
        let _ = std::fs::remove_dir_all(self.paths.space_state(id));
    }
}

/// What [`delete_record`] gave the user.
struct Deleted {
    /// The user's logins the space stood for on its assigned issues.
    assignees: Vec<Dropped>,
    /// The assigned issues whose agent account the removal settles.
    issues: Vec<ItemRef>,
    follow_ups: FollowUps,
}

/// Refuses `worktree` once a space works there again.
pub(super) fn ensure_unworked(state: &shoal_store::State, worktree: &WorktreeId) -> Result<()> {
    if let Some(worker) = shoal_store::spaces::working_in(state, worktree).next() {
        anyhow::bail!(
            "{} works in worktree {worktree} again since its restore; remove again",
            shoal_store::spaces::shown(state, &worker.id)
        );
    }
    Ok(())
}

/// Runs once the spaces below are gone, in one transaction with what the
/// space recorded: the user gets its unread messages and the requests it
/// decides, such as an issue proposal that outlives it. Its attached files
/// stay until `expires_at`, the pending reviews it writes or of it go, and
/// its open threads close, and its blockers go with them.
fn delete_record(
    tx: &Write<'_>,
    records: &dyn Records,
    (id, taken): (&SpaceId, &[SpaceId]),
    cause: crate::model::EventCause,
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
    let (_, threads) = threads::close(tx, records.coordination(), id, CloseCause::Removal)?;
    let reached = crate::accesses::records::reached_by(&tx.state(), id);
    let reads_ended = crate::accesses::records::told_of_going(&tx.state(), id, taken, &reached);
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

/// What keeps a space for the stopped work `saved` keeps, but for the
/// executions `excepted` selects: recovery while a restore of one is
/// `underway`, else `shoal resume`, which alone brings the rest back; none
/// when nothing else is saved.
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
