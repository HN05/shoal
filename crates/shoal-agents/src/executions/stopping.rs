use super::{Connections, lifecycle, registrations, stop_requests};
use crate::Agents;
use crate::follow_ups::{Call, FollowUps};
use crate::fsutil::off_runtime;
use crate::log;
use crate::model::Execution;
use crate::model::QueueEntry;
use crate::model::Space;
use crate::model::StoppedSpace;
use crate::model::Workspace;
use crate::process::execution::Processes;
use crate::process::identity::Identity;
use crate::protocol::timing;
use crate::protocol::{QueuedLaunches, UntrackedProcesses};
use crate::state::WorkspaceState;
use crate::state::{ExecutionState, QueueKind};
use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store;
use std::collections::HashSet;
use tokio::time::{Instant, sleep};

use crate::daemon::Daemon;
use shoal_daemon_base::claims::handovers::Handovers;
use shoal_daemon_base::jobs::JobStop;
use shoal_daemon_base::stops::HandoverHold;
pub use shoal_daemon_base::stops::{Save, StopPolicy, StopRequest};

pub struct SpaceStop {
    /// The caller confirmed that such an execution ended, once nothing of it is
    /// visible.
    pub acknowledge_unproven: bool,
    pub launches: QueuedLaunches,
    pub processes: UntrackedProcesses,
}

pub struct StopCandidates {
    targets: HashSet<SpaceId>,
    converting: HashSet<SpaceId>,
    cancels: bool,
}

impl StopCandidates {
    pub fn stops(&self, state: &shoal_store::State, space: &Space) -> bool {
        let id = &space.id;
        let requested = || !crate::saved_agents::rows::restore_requests(state, id).is_empty();
        shoal_protocol::target_checks::bulk_stop(
            space,
            self.converting.contains(id),
            self.targets.contains(id) || requested(),
            self.cancels,
        )
    }
}

fn running_workspaces(state: &shoal_store::State) -> HashSet<SpaceId> {
    (shoal_store::executions::all(state).into_iter())
        .filter(|execution| execution.state.connected())
        .map(|execution| execution.space_id.clone())
        .collect()
}

#[derive(Debug)]
pub struct UnprovenStop {
    pub execution: ExecutionId,
}

impl std::fmt::Display for UnprovenStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "execution {} has no visible processes, but Shoal never recorded how it was launched, so it cannot prove the execution ended",
            self.execution
        )
    }
}

impl std::error::Error for UnprovenStop {}

fn pids<'a>(processes: impl IntoIterator<Item = &'a Identity>) -> String {
    processes
        .into_iter()
        .map(|process| process.pid.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Protected {
    Stop,
    Keep,
}

#[derive(Clone, Copy)]
struct Stopping<'a> {
    request: &'a StopRequest,
    protected: Protected,
    policy: StopPolicy,
    keep: Keep,
}

#[derive(Clone, Copy)]
enum Keep {
    Records,
    LastSessions { launches: QueuedLaunches },
}

impl Keep {
    fn holds_conversion(self) -> bool {
        matches!(self, Self::LastSessions { .. })
    }
}

impl Agents {
    /// The queue gate keeps restores and launches from moving between the queue
    /// and their agents meanwhile. One snapshot covers executions and restore
    /// requests, so a stop that saves a request before ending its execution
    /// cannot escape both checks.
    pub async fn stop_targets(
        &self,
        daemon: &dyn Daemon,
        launches: QueuedLaunches,
    ) -> Result<Vec<Space>> {
        let _gate = self.claim_admission().await?;
        self.stop_targets_now(daemon, launches).await
    }

    async fn stop_targets_now(
        &self,
        daemon: &dyn Daemon,
        launches: QueuedLaunches,
    ) -> Result<Vec<Space>> {
        let candidates = self.stop_candidates(launches)?;
        let spaces = daemon.spaces().present_spaces().await?;
        let state = self.store.state();
        Ok((spaces.into_iter())
            .filter(|space| candidates.stops(&state, space))
            .collect())
    }

    /// Read without the queue gate, for a report that a later one corrects: a
    /// restore or launch moving between the queue and its agent meanwhile may
    /// leave its space out.
    pub fn stop_candidates(&self, launches: QueuedLaunches) -> Result<StopCandidates> {
        let state = self.store.state();
        let mut targets = running_workspaces(&state);
        let converting = self.records.spaces().converting_to_workspaces(&state);
        targets.extend(converting.iter().cloned());
        targets.extend(crate::queue::stopped::queued_restore_workspaces(&state)?);
        let cancels = launches == QueuedLaunches::Cancel;
        if cancels {
            targets.extend(crate::queue::store::spaces_of_kinds(
                &state,
                &[QueueKind::Launch],
            ));
            targets.extend(self.agent_queue.waiting_command_spaces());
        }
        Ok(StopCandidates {
            targets,
            converting,
            cancels,
        })
    }

    pub async fn stop_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        request: StopRequest,
    ) -> Result<()> {
        self.stop_space_executions(
            daemon,
            selector,
            request,
            Protected::Stop,
            StopPolicy::RequireCompleteProof,
            Keep::Records,
        )
        .await?;
        Ok(())
    }

    /// A workspace whose preparation waits runs nothing, so its stop only
    /// cancels the agent waiting there.
    pub async fn check_stop(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<()> {
        match workspace.preparation_waits {
            Some(_) => Ok(()),
            None => daemon.lifecycles().check_lifecycle(&workspace.id).await,
        }
    }

    /// Executions whose launch identity was never recorded count as ended with
    /// `acknowledge_unproven` once nothing of them is visible, because the
    /// caller confirmed it.
    pub async fn stop_space_manually(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        acknowledge_unproven: bool,
        launches: QueuedLaunches,
    ) -> Result<StoppedSpace> {
        if let Some(run) = (daemon.job_stops().cancel_job_in(selector, JobStop::Stop)).await? {
            return Ok(StoppedSpace {
                cancelled_run: Some(run),
                ..StoppedSpace::default()
            });
        }
        let policy = if acknowledge_unproven {
            StopPolicy::Acknowledged
        } else {
            StopPolicy::RequireCompleteProof
        };
        let keep = Keep::LastSessions { launches };
        let cancelled = self
            .stop_space_executions(
                daemon,
                selector,
                StopRequest::manual(),
                Protected::Stop,
                policy,
                keep,
            )
            .await?;
        Ok(StoppedSpace {
            cancelled,
            ..StoppedSpace::default()
        })
    }

    pub async fn stop_space_at_request(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        stop: SpaceStop,
    ) -> Result<StoppedSpace> {
        let mut stopped = self
            .stop_space_manually(daemon, selector, stop.acknowledge_unproven, stop.launches)
            .await?;
        if stopped.cancelled_run.is_some() {
            return Ok(stopped);
        }
        if let UntrackedProcesses::Stop { requester } = stop.processes {
            stopped.other_processes = (daemon
                .processes()
                .stop_untracked_processes(selector, requester))
            .await?;
        }
        // A read that fails reports nothing saved rather than failing the stop.
        stopped.saved =
            (self.saved_work(daemon, selector).await).is_ok_and(|saved| !saved.is_empty());
        Ok(stopped)
    }

    pub async fn stop_unprotected(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        cause: EndCause,
    ) -> Result<()> {
        let request = StopRequest::requested(cause, Save::Everything);
        self.stop_keeping_restores(daemon, selector, request).await
    }

    pub async fn stop_keeping_restores(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        request: StopRequest,
    ) -> Result<()> {
        self.stop_space_executions(
            daemon,
            selector,
            request,
            Protected::Keep,
            StopPolicy::RequireCompleteProof,
            Keep::Records,
        )
        .await?;
        Ok(())
    }

    /// Stops a workspace's executions under one reservation of its lifecycle,
    /// so no execution registers meanwhile and no other stop keeps the saved
    /// agents first.
    async fn stop_space_executions(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        request: StopRequest,
        protected: Protected,
        policy: StopPolicy,
        keep: Keep,
    ) -> Result<Vec<QueueEntry>> {
        let id = daemon.spaces().space(selector).await?.id;
        // Held until the space stopped, so no conversion starts an agent
        // there meanwhile.
        let claimed = match request.handovers {
            HandoverHold::Free => Some(self.claim_stop(daemon, &id, keep).await?),
            // It waits for nothing of the space's: whatever its caller holds
            // may be what that waits for.
            within => self.claims.handover_within(&id, within).await?,
        };
        let request = match &claimed {
            Some(claimed) => request.within(HandoverHold::Within(claimed.authority())),
            None => request,
        };
        let stopping = Stopping {
            request: &request,
            protected,
            policy,
            keep,
        };
        // Read once claimed: a conversion that ended meanwhile may have
        // changed what the space is.
        let space = daemon.spaces().space(&SpaceSelector::id(&id)).await?;
        let stopped = self.stop_claimed_space(daemon, space, stopping).await;
        if let Some(claimed) = claimed {
            claimed.release().await?;
        }
        stopped
    }

    async fn claim_stop(&self, daemon: &dyn Daemon, id: &SpaceId, keep: Keep) -> Result<Handovers> {
        let holds = keep.holds_conversion();
        loop {
            (daemon.conversions().begin_converting_stop(id, holds)).await?;
            let claimed = self.claims.handovers([id]).await?;
            if !daemon.conversions().makes_worktree(id).await? {
                return Ok(claimed);
            }
            claimed.release().await?;
        }
    }

    async fn stop_claimed_space(
        &self,
        daemon: &dyn Daemon,
        space: Space,
        stopping: Stopping<'_>,
    ) -> Result<Vec<QueueEntry>> {
        match space.into_workspace() {
            Ok(workspace) => {
                self.stop_workspace_executions(daemon, workspace, stopping)
                    .await
            }
            Err(chat) => {
                let holds = stopping.keep.holds_conversion();
                let stopped = self.stop_and_keep(daemon, &chat.id, stopping).await;
                // One recorded before its agent stopped goes on only once
                // this stop releases the hand-over.
                let held = match holds {
                    true => (daemon.conversions().hold_converting_agent(&chat.id)).await,
                    false => Ok(()),
                };
                self.follow_up(
                    daemon,
                    FollowUps::call(Call::ReleaseStopped(chat.id.clone(), chat.name.clone())),
                )
                .await;
                held.and(stopped)
            }
        }
    }

    async fn stop_workspace_executions(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        stopping: Stopping<'_>,
    ) -> Result<Vec<QueueEntry>> {
        // Setup is no agent's, so a workspace still preparing after a
        // conversion has only the converting agent to stop.
        if workspace.state == WorkspaceState::Preparing
            && (daemon.conversions())
                .stop_converting_agent(&workspace.id)
                .await?
        {
            return Ok(Vec::new());
        }
        // Nothing runs where the preparation waits, which goes on waiting;
        // one that started meanwhile is stopped as any preparing workspace.
        if workspace.preparation_waits.is_some()
            && let Some(cancelled) =
                (self.stop_waiting(daemon, &workspace.id, &stopping.keep)).await?
        {
            return Ok(cancelled);
        }
        let reserved = daemon
            .lifecycles()
            .reserve_lifecycle(&workspace.id, WorkspaceState::Stopping)
            .await?;
        let result = async {
            // Once reserved, so a conversion recorded meanwhile, which needs
            // a ready workspace, is found here.
            if stopping.keep.holds_conversion() {
                (daemon.conversions().hold_converting_agent(&workspace.id)).await?;
            }
            (daemon.conversions().stop_converting_agent(&workspace.id)).await?;
            self.stop_and_keep(daemon, &workspace.id, stopping).await
        }
        .await;
        // A stop waiting for the user's confirmation has not failed.
        let failure = result
            .as_ref()
            .err()
            .filter(|error| error.downcast_ref::<UnprovenStop>().is_none());
        let error = (failure.map(|e| format!("{e:#}"))).or(workspace.repository.worktree.error);
        (daemon.lifecycles().release_lifecycle(reserved, error)).await?;
        // The stopped agents' leases waited for the stop to end.
        self.follow_up(
            daemon,
            FollowUps::call(Call::ReleaseStopped(
                workspace.id.clone(),
                workspace.name.clone(),
            )),
        )
        .await;
        result
    }

    async fn cancel_launches(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        keep: &Keep,
    ) -> Result<Vec<QueueEntry>> {
        match keep {
            Keep::LastSessions {
                launches: QueuedLaunches::Cancel,
                ..
            } => {
                self.cancel_waiting_commands(id);
                self.cancel_launches_in(daemon, id).await
            }
            Keep::LastSessions { .. } | Keep::Records => Ok(Vec::new()),
        }
    }

    fn cancel_waiting_commands(&self, id: &SpaceId) {
        (self.agent_queue).cancel_waiting_in(id, "its space was stopped");
    }

    /// `None` once the preparation no longer waits.
    async fn stop_waiting(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        keep: &Keep,
    ) -> Result<Option<Vec<QueueEntry>>> {
        match keep {
            Keep::LastSessions {
                launches: QueuedLaunches::Cancel,
                ..
            } => {
                self.cancel_waiting_commands(id);
                self.cancel_launches_while_preparation_waits(daemon, id)
                    .await
            }
            Keep::LastSessions { .. } | Keep::Records => {
                let id = id.to_owned();
                let records = self.records.clone();
                let waits = (self.store)
                    .read(move |db| records.setups().preparation_waits(db, &id))
                    .await?;
                Ok(waits.map(|_| Vec::new()))
            }
        }
    }

    async fn stop_and_keep(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        stopping: Stopping<'_>,
    ) -> Result<Vec<QueueEntry>> {
        let Stopping {
            request,
            protected,
            policy,
            keep,
        } = stopping;
        // Before stopping, so an admission cannot start one after.
        let cancelled = self.cancel_launches(daemon, id, &keep).await?;
        let cause = request.cause.clone();
        // Before stopping, so a restore admitted meanwhile cannot start
        // after, and again once stopped, for the request of an agent a
        // signal was ending meanwhile.
        if protected == Protected::Stop {
            self.cancel_stopped_restores(daemon, id, &cause).await?;
        }
        self.stop_executions_keeping(daemon, id, policy, request, protected)
            .await?;
        if protected == Protected::Stop {
            self.cancel_stopped_restores(daemon, id, &cause).await?;
        }
        if let Keep::LastSessions { .. } = keep {
            (self.keep_stopped_as_last_sessions(daemon, &SpaceSelector::id(id))).await?;
        }
        Ok(cancelled)
    }

    /// Wrappers that can reattach detach, keeping their commands running. The
    /// rest stop as `shoal stop` does, which leaves resumable records. The
    /// startup audit handles wrappers that miss the bound.
    pub async fn stop_for_shutdown(&self, daemon: &dyn crate::daemon::Daemon) -> HashSet<SpaceId> {
        let deadline = Instant::now() + timing::WORKSPACE_STOP_TIMEOUT;
        let request = StopRequest {
            save: Save::Everything,
            ..StopRequest::shutdown(EndCause::DaemonStop)
        };
        let stopping = self.ask_to_stop_for_shutdown(daemon, &request).await;
        while Instant::now() < deadline && self.executions.has_connections().await {
            sleep(timing::WORKSPACE_STOP_POLL_INTERVAL).await;
        }
        stopping
    }

    /// Recorded as any stop is for one whose wrapper stops with the daemon. The
    /// rest detach, which leaves the next daemon no stop to resume.
    async fn ask_to_stop_for_shutdown(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        request: &StopRequest,
    ) -> HashSet<SpaceId> {
        let connections = self.executions.shut_down().await;
        let stopping = registrations::stopping_with_daemon(&self.store.state());
        for id in connections.connected() {
            let asked = match stopping.contains_key(&id) {
                true => self
                    .request_stop(daemon, &connections, &id, request)
                    .await
                    .map(drop),
                false => connections.ask_to_stop(&id).await,
            };
            if let Err(error) = asked {
                log!("execution {id} not asked to stop for the shutdown: {error:#}");
            }
        }
        stopping.into_values().collect()
    }

    /// A wrapper that has not paused its agent yet for a stop cuts it off too,
    /// so an update waits for the agent's restore.
    pub async fn spaces_an_exit_cuts_off(&self) -> Result<HashSet<SpaceId>> {
        let state = self.store.state();
        let stopping = registrations::stopping_with_daemon(&state).into_values();
        let pausing = crate::saved_agents::rows::pausing(&state).into_values();
        Ok(stopping.chain(pausing).collect())
    }

    /// Records the request before the wrapper hears of it. Returns whether the
    /// execution ends, so a stop waits for its end.
    pub async fn request_stop(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        connections: &Connections<'_>,
        id: &ExecutionId,
        request: &StopRequest,
    ) -> Result<bool> {
        if !connections.is_connected(id) {
            return Ok(false);
        }
        let (record_id, recorded) = (id.to_owned(), request.clone());
        let failures = self.restarts.failures.clone();
        let (ends, follow_ups) = (self.store)
            .write(move |tx| {
                let ends = lifecycle::record_stop(tx, &record_id, &recorded)?;
                let cancelled = crate::restarts::record::cancel(tx, &record_id, &failures)?;
                Ok((ends, cancelled))
            })
            .await?;
        self.follow_up(daemon, follow_ups).await;
        if ends {
            connections.ask_to_stop(id).await?;
        }
        Ok(ends)
    }

    pub async fn stop_request(&self, id: &ExecutionId) -> Option<StopRequest> {
        match stop_requests::get(&self.store.state(), id) {
            Some(request) => Some(request),
            None => (self.executions)
                .with_agent(id, |agent| agent.unrecorded_stop.clone())
                .await
                .flatten(),
        }
    }

    pub async fn stop_disconnected(
        &self,
        daemon: &dyn Daemon,
        execution: &Execution,
        policy: StopPolicy,
    ) -> Result<()> {
        let processes = self.execution_processes(daemon, execution).await?;
        processes.stop().await?;
        let after = self.execution_processes(daemon, execution).await?;
        ensure!(
            after.owned.is_empty(),
            "processes of execution {} survived stopping: {}",
            execution.id,
            pids(&after.owned)
        );
        // Its wrapper is gone and saved nothing, so the stop saves its agent
        // for `shoal resume`, or for the removal record to keep, before the
        // execution goes.
        (self.save_unreported_stop(daemon, execution, &EndCause::UserStop)).await?;
        if policy == StopPolicy::ForRemoval {
            return Ok(());
        }
        ensure!(
            processes.group_candidates.is_empty(),
            "processes Shoal cannot verify share the process group of execution {}: {}; stop them yourself, then run shoal stop again",
            execution.id,
            pids(&processes.group_candidates)
        );
        ensure!(
            !after.has_survivors(),
            "execution {} still has processes after stopping; check them, then run shoal stop again",
            execution.id
        );
        ensure!(
            after.launch_recorded || policy == StopPolicy::Acknowledged,
            UnprovenStop {
                execution: execution.id.clone(),
            }
        );
        ensure!(
            after.unreadable.is_empty(),
            "Shoal cannot read the environment of processes that may belong to execution {}: {}; check them, then run shoal stop again",
            execution.id,
            pids(&after.unreadable)
        );
        if !after.launch_recorded {
            self.ensure_worktree_unused(&execution.id).await?;
        }
        self.forget_execution(daemon, &execution.id).await
    }

    /// What runs below another execution's agent wrapper, such as the agent a
    /// `start --here` among them runs, is that agent's, though it carries this
    /// execution's marker.
    async fn execution_processes(
        &self,
        daemon: &dyn Daemon,
        execution: &Execution,
    ) -> Result<Processes> {
        let scan = (self.inventories)
            .scan(HashSet::from([execution.id.clone()]))
            .await?;
        self.inspect_execution(daemon, execution, &scan).await
    }

    /// An acknowledgement that an unprovable execution ended cannot cover a
    /// visible process. A space without a worktree runs in a directory it
    /// shares, which this does not tell apart.
    async fn ensure_worktree_unused(&self, id: &ExecutionId) -> Result<()> {
        let Some(path) = self.recorded_worktree_path(id) else {
            return Ok(());
        };
        let users = if off_runtime::is_dir(&path).await? {
            crate::process::in_directory(&path).await?
        } else {
            Vec::new()
        };
        ensure!(
            users.is_empty(),
            "processes still use the workspace directory: {}; stop them, then run shoal stop again",
            users.join(", ")
        );
        Ok(())
    }

    pub async fn stop_executions(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        policy: StopPolicy,
        request: &StopRequest,
    ) -> Result<()> {
        self.stop_executions_keeping(daemon, id, policy, request, Protected::Stop)
            .await
    }

    /// The agent of a space that `id`'s worktree was added to is handed over first.
    async fn stop_executions_keeping(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        policy: StopPolicy,
        request: &StopRequest,
        protected: Protected,
    ) -> Result<()> {
        (daemon.conversions())
            .hand_over_before_removal(id, request.handovers)
            .await?;
        self.stop_recorded_executions(daemon, id, policy, request, protected)
            .await
    }

    pub async fn stop_space_agent_executions(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        request: &StopRequest,
    ) -> Result<()> {
        let policy = StopPolicy::RequireCompleteProof;
        (self.stop_recorded_executions(daemon, id, policy, request, Protected::Stop)).await
    }

    async fn stop_recorded_executions(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        policy: StopPolicy,
        request: &StopRequest,
        protected: Protected,
    ) -> Result<()> {
        let id = id.to_owned();
        let deadline = Instant::now() + timing::WORKSPACE_STOP_TIMEOUT;
        loop {
            let connections = self.executions.connections().await;
            let executions = shoal_store::executions(&self.store.state(), &id)?;
            if executions.is_empty() {
                return Ok(());
            }
            let mut waiting = Vec::new();
            let mut disconnected = Vec::new();
            for execution in executions {
                if !connections.is_connected(&execution.id) {
                    disconnected.push(execution);
                } else if self
                    .stop_connected(daemon, &connections, &execution.id, request, protected)
                    .await?
                {
                    waiting.push(execution);
                }
            }
            drop(connections);
            for execution in disconnected {
                self.stop_disconnected(daemon, &execution, policy).await?;
            }
            if waiting.is_empty() {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "timed out waiting for workspace processes to stop: {}",
                waiting
                    .iter()
                    .map(stop_progress)
                    .collect::<Vec<_>>()
                    .join("; ")
            );
            sleep(timing::WORKSPACE_STOP_POLL_INTERVAL).await;
        }
    }

    pub async fn await_execution_end(&self, space: &SpaceId, id: &ExecutionId) -> Result<()> {
        let deadline = Instant::now() + timing::WORKSPACE_STOP_TIMEOUT;
        loop {
            let executions = shoal_store::executions(&self.store.state(), space)?;
            let Some(execution) = executions.iter().find(|execution| execution.id == *id) else {
                return Ok(());
            };
            ensure!(
                Instant::now() < deadline,
                "timed out waiting for the agent's wrapper to stop: {}",
                stop_progress(execution)
            );
            sleep(timing::WORKSPACE_STOP_POLL_INTERVAL).await;
        }
    }

    /// `protected` keeps an agent that protection stopped waiting for its
    /// restore. Returns whether the execution ends, so the stop waits for its
    /// end.
    async fn stop_connected(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        connections: &Connections<'_>,
        id: &ExecutionId,
        request: &StopRequest,
        protected: Protected,
    ) -> Result<bool> {
        if self.agent_overload(id).await.is_some() {
            if protected == Protected::Keep {
                return Ok(false);
            }
            self.forget_agent_stop(id).await;
        }
        self.request_stop(daemon, connections, id, request).await
    }
}

fn stop_progress(execution: &Execution) -> String {
    let step = match execution.state {
        ExecutionState::Finished => "command exited, completion not recorded yet",
        ExecutionState::StoppingSurvivors => "command exited, stopping its remaining processes",
        ExecutionState::Verifying => "command exited, verifying that its processes stopped",
        _ if execution.child.is_none() => "command not started",
        _ => "command still running",
    };
    format!("execution {}: {step}", execution.id)
}
