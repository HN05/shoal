//! What the daemon tracks of a connected agent stays in memory, so a daemon
//! restart never turns an unknown execution into an automatic signal target.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_schedule::stopping::{Stop, StopOrder};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use tokio::sync::watch;

use crate::Agents;
use crate::capacity::Activity;
pub use crate::model::Protection;
use crate::overload::Pressure;
use crate::queue::Grant;
use crate::queue::RestoreLink;
use crate::turns::Turn;

use crate::agent::ModelChoice;
use crate::daemon::Daemon;
use crate::follow_ups::{Call, FollowUps};
use crate::log;
use crate::protocol::timing;
use crate::state::AgentState;
use crate::state::TurnFailure;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::signals::Wake;

pub mod due_updates;
pub mod end_alerts;
pub mod forks;
pub mod idle_stop;
pub mod input;
pub mod interrupts;
pub mod make_room;
pub mod marked_turns;
pub mod restart;
pub mod stop_order;
pub mod stops;
mod tracking;
pub use restart::Requested;
pub use restart::RestartWaits;
pub use stops::recorded as stop_recorded;
use tracking::Change;

pub trait ProtectionExt {
    fn load(pressure: Pressure) -> Self;

    /// Wrappers handle a restart's and an idle stop's protection as any stop
    /// they restore.
    fn restart() -> Self;

    fn is_restart(&self) -> bool;

    fn idle(cause: EndCause) -> Self;

    fn retrying(failure: TurnFailure) -> Self;

    fn is_idle(&self) -> bool;

    fn is_blocked(&self) -> bool;

    fn follows_overload_recovery(&self) -> bool;

    /// An idle stop's restore waits for an update even once the assignment is
    /// done, since the agent ran until Shoal stopped it. A blocked one's would
    /// only restore an agent with nothing left to do, since `shoal done`
    /// removes the blockers.
    fn ends_with_assignment(&self) -> bool;
}

impl ProtectionExt for Protection {
    fn load(pressure: Pressure) -> Self {
        Self {
            cause: pressure.cause(),
            between_turns: false,
        }
    }

    fn restart() -> Self {
        Self {
            cause: EndCause::Restart,
            between_turns: false,
        }
    }

    fn is_restart(&self) -> bool {
        self.cause == EndCause::Restart
    }

    fn idle(cause: EndCause) -> Self {
        Self {
            cause,
            between_turns: true,
        }
    }

    fn retrying(failure: TurnFailure) -> Self {
        Self::idle(match failure {
            TurnFailure::RateLimited => EndCause::RateLimited,
            _ => EndCause::TurnRetry,
        })
    }

    fn is_idle(&self) -> bool {
        matches!(
            self.cause,
            EndCause::IdleSleep
                | EndCause::MakingRoom
                | EndCause::Blocked
                | EndCause::RateLimited
                | EndCause::TurnRetry
        )
    }

    fn is_blocked(&self) -> bool {
        self.cause == EndCause::Blocked
    }

    fn follows_overload_recovery(&self) -> bool {
        !self.is_idle()
    }

    fn ends_with_assignment(&self) -> bool {
        !self.is_idle() || self.is_blocked()
    }
}

pub struct CallerAgent {
    pub execution: ExecutionId,
    pub name: crate::agent::Agent,
    pub space_id: SpaceId,
}

pub struct Agent {
    name: crate::agent::Agent,
    model: ModelChoice,
    mode: crate::config::modes::ModeName,
    narrowing: crate::config::permissions::PermissionsConfig,
    workspace: SpaceName,
    pub workspace_id: SpaceId,
    started: Instant,
    recover: bool,
    stop: watch::Sender<bool>,
    pub(crate) wrapper: crate::outdated_wrappers::WrapperRelease,
    pub typed_at: Option<crate::time::UnixTime>,
    /// The store could not record this stop, as on a full disk, but the agent's
    /// wrapper hears it all the same. A restart forgets it.
    pub unrecorded_stop: Option<crate::executions::StopRequest>,
}

impl Agent {
    pub fn running_for(&self) -> std::time::Duration {
        self.started.elapsed()
    }

    pub fn tracked(&self) -> TrackedAgent {
        TrackedAgent {
            name: self.name.clone(),
            model: self.model.clone(),
            mode: self.mode.clone(),
            narrowing: self.narrowing,
            new_session: None,
        }
    }

    fn ensure_not_stopped(
        &self,
        stopped: Option<&(Protection, SpaceSelector)>,
    ) -> anyhow::Result<()> {
        if let Some((protection, space)) = stopped {
            anyhow::bail!(
                "{} is stopped ({}) and resumes once {}; restore it now with shoal queue start {space}",
                self.name,
                protection.cause,
                protection.wakes(),
            );
        }
        anyhow::ensure!(!*self.stop.borrow(), "{} is already stopping", self.name);
        Ok(())
    }

    pub(crate) fn resumable(&self) -> bool {
        self.recover
    }

    pub(crate) fn running(&self) -> bool {
        !self.stop.is_closed() && !*self.stop.borrow()
    }
}

pub fn end_agent_session(
    tx: &shoal_store::Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    agent: &TrackedAgent,
    session: crate::executions::decide::exit::Session,
    turn: Option<AgentState>,
) -> anyhow::Result<FollowUps> {
    use crate::executions::decide::exit::Session;
    use crate::saved_agents::{rows, sessions};
    let mut follow_ups = FollowUps::default();
    if session == Session::KeepLast {
        let carried = sessions::continued(&tx.state(), execution);
        let last = crate::execution::recovery::LastSession {
            execution: execution.clone(),
            agent: agent.name.normalized(),
            session: carried.session,
            moved: carried.moved,
            copied: carried.copied,
            converted: carried.converted,
            handoff: carried.handoff,
            restart: carried.restart,
            origin: None,
            stop: None,
            turn,
            model: agent.model.clone(),
            mode: agent.mode.clone(),
            narrowing: agent.narrowing,
        };
        follow_ups = rows::save_last_session(tx, space, last, crate::time::UnixTime::now())?;
    }
    sessions::forget(tx, execution);
    Ok(follow_ups)
}

impl Agents {
    pub async fn post_agent_exit(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        agent: &crate::agent::Agent,
        exit_code: Option<i32>,
        complete: bool,
    ) {
        // Processes that are not proven stopped may still write; removal or
        // the next checkpoint keeps what they leave.
        if complete && space.worktree().is_some() {
            self.follow_up(daemon, FollowUps::call(Call::Checkpoint(space.id.clone())))
                .await;
        }
        if let Err(error) = (daemon
            .hooks()
            .run_agent_exit_hook(space, agent, exit_code, complete))
        .await
        {
            self.follow_up(
                daemon,
                FollowUps::notify_space(
                    &space.name,
                    &space.id,
                    AlertKind::HookFailed,
                    format!("agent exited; {error:#}"),
                ),
            )
            .await;
        }
        // The agent ran until now, which kept its space from cleanup.
        self.follow_up(daemon, FollowUps::wake(Wake::Cleanup)).await;
    }

    /// `running` is how long the agent has already run, so a reattached
    /// agent keeps its place in the newest-first overload order.
    #[expect(
        clippy::too_many_arguments,
        reason = "the agent and the space it runs in, beside the daemon"
    )]
    pub async fn track_agent(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        tracked: &TrackedAgent,
        workspace_id: &SpaceId,
        workspace: &SpaceName,
        recover: bool,
        running: Duration,
    ) {
        self.record_execution_agent(daemon, id, tracked, Change::Tracking(workspace_id.clone()))
            .await;
        (self.remember_agent(
            daemon,
            id,
            tracked,
            workspace_id,
            workspace,
            recover,
            running,
        ))
        .await;
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the agent and the space it runs in, beside the daemon"
    )]
    async fn remember_agent(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        tracked: &TrackedAgent,
        workspace_id: &SpaceId,
        workspace: &SpaceName,
        recover: bool,
        running: Duration,
    ) {
        let connections = self.executions.connections().await;
        let Some(stop) = connections.stop_channel(id) else {
            return;
        };
        let agent = Agent {
            name: tracked.name.clone(),
            model: tracked.model.clone(),
            mode: tracked.mode.clone(),
            narrowing: tracked.narrowing,
            workspace: workspace.clone(),
            workspace_id: workspace_id.clone(),
            started: Instant::now()
                .checked_sub(running)
                .unwrap_or_else(Instant::now),
            recover,
            stop: stop.clone(),
            wrapper: Default::default(),
            typed_at: None,
            unrecorded_stop: None,
        };
        connections
            .with_agents(|agents| agents.insert(id.clone(), agent))
            .await;
        // Once tracked, the agent takes its slot in what this machine's
        // capacity reads.
        self.follow_up(daemon, FollowUps::wake(Wake::Agents)).await;
    }

    /// The agent runs while the caller holds the returned receiver of its stop.
    #[cfg(test)]
    pub(crate) async fn track_unconnected(
        &self,
        id: &ExecutionId,
        space: &SpaceId,
        space_name: &SpaceName,
        name: crate::agent::Agent,
    ) -> watch::Receiver<bool> {
        let tracked = TrackedAgent::named(name);
        let (stop, stopped) = watch::channel(false);
        let agent = Agent {
            name: tracked.name,
            model: tracked.model,
            mode: tracked.mode,
            narrowing: tracked.narrowing,
            workspace: space_name.clone(),
            workspace_id: space.clone(),
            started: Instant::now(),
            recover: false,
            stop,
            wrapper: Default::default(),
            typed_at: None,
            unrecorded_stop: None,
        };
        (self.executions)
            .with_agents(|agents| agents.insert(id.clone(), agent))
            .await;
        stopped
    }

    pub async fn give_agent_narrowing(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        narrowing: crate::config::permissions::PermissionsConfig,
    ) {
        let tracked = (self.executions)
            .with_agent(id, |agent| {
                agent.narrowing = narrowing;
                agent.tracked()
            })
            .await;
        if let Some(tracked) = tracked {
            self.record_execution_agent(daemon, id, &tracked, Change::Narrowing)
                .await;
        }
    }

    pub async fn pause_agent_execution(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        workspace_id: &SpaceId,
        patience: Duration,
    ) -> anyhow::Result<Pause> {
        let record = self
            .space_executions(workspace_id)
            .await?
            .into_iter()
            .find(|execution| execution.id == *id)
            .ok_or_else(|| anyhow::anyhow!("execution no longer exists"))?;
        if let Some(issue) =
            await_process_proof(patience, || self.stop_agent_survivors(daemon, &record)).await
        {
            return Ok(Pause::Unproven(issue));
        }
        let record_id = id.to_owned();
        self.store
            .write(move |db| {
                crate::executions::records::update(db, &record_id, |record| {
                    record.child = None;
                    record.group_id = None;
                });
                Ok(())
            })
            .await?;
        Ok(Pause::Paused)
    }

    /// An agent's turn is kept first, while the work it left running still
    /// shows whether it was in flight. Returns the scan this takes when that
    /// finds nothing of the execution left, since otherwise only a later one
    /// decides.
    pub async fn stop_exited_processes(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
    ) -> Option<crate::process::identity::Scan> {
        let stopped = async {
            let record = shoal_store::find_execution(&self.store.state(), id)?
                .ok_or_else(|| anyhow::anyhow!("execution no longer exists"))?;
            let scan = self.scan_processes(&record).await?;
            self.keep_stopped_turn(daemon, id, Some(&scan)).await;
            let processes = self.inspect_execution(daemon, &record, &scan).await?;
            if processes.command_stopped() {
                return Ok(Some(scan));
            }
            processes.stop_owned().await?;
            anyhow::Ok(None)
        };
        stopped.await.unwrap_or_else(|error| {
            log!("processes of exited execution {id} not stopped: {error:#}");
            None
        })
    }

    async fn stop_agent_survivors(
        &self,
        daemon: &dyn Daemon,
        record: &crate::model::Execution,
    ) -> Option<String> {
        // A demo's viewer spawning meanwhile is spared once recorded.
        let spawning = daemon.viewers().viewer_spawn_lock(&record.id);
        let _spawning = spawning.lock().await;
        let mut processes = match self.inspect_processes(daemon, record).await {
            Ok(processes) => processes,
            Err(error) => return Some(format!("process inspection failed: {error:#}")),
        };
        if let Ok(Some(viewer)) = daemon.viewers().viewer_group(&record.id).await {
            processes.spare_group(viewer);
        }
        if let Some(issue) = processes.completion_issue() {
            // A survivor can fork while stopping, so only a later scan proves the stop.
            return Some(match processes.stop_owned().await {
                Ok(()) => issue,
                Err(error) => format!("{issue}; {error:#}"),
            });
        }
        // The daemon forgets a stopped child only after proving the stop, so
        // a reattached waiting wrapper's record needs no launch identity.
        let proven_before =
            record.wrapper.is_some() && record.child.is_none() && record.group_id.is_none();
        (!processes.visibility_complete() && !proven_before)
            .then(|| "its launch identity is incomplete".into())
    }

    async fn inspect_processes(
        &self,
        daemon: &dyn Daemon,
        record: &crate::model::Execution,
    ) -> anyhow::Result<crate::process::execution::Processes> {
        let scan = self.scan_processes(record).await?;
        self.inspect_execution(daemon, record, &scan).await
    }

    async fn scan_processes(
        &self,
        record: &crate::model::Execution,
    ) -> anyhow::Result<crate::process::identity::Scan> {
        let ids = std::collections::HashSet::from([record.id.clone()]);
        self.inventories.scan(ids).await
    }

    pub async fn notify_restore_waits(&self, daemon: &dyn Daemon, id: &ExecutionId, issue: &str) {
        let Some((name, workspace, workspace_id)) = self
            .executions
            .with_agent(id, |agent| {
                let (workspace, id) = (agent.workspace.clone(), agent.workspace_id.clone());
                (agent.name.clone(), workspace, id)
            })
            .await
        else {
            return;
        };
        log!("restore of {name} in {workspace} waits for its processes to stop: {issue}");
        let space = self.shown_space(&workspace_id);
        self.follow_up(daemon,FollowUps::notify_space(
            &workspace,
            &workspace_id,
            AlertKind::RecoveryBlocked,
            format!("Automatic restore of {name} waits until its remaining processes exit: {issue}; shoal stop {space} cancels the restore"),
        )).await;
        self.restart_waits(daemon, id, issue).await;
    }

    /// Runs under the queue gate, so a shutdown that begins meanwhile finds the
    /// agent running.
    pub async fn resume_agent_execution(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        admitted: Option<AdmittedRestore>,
    ) -> anyhow::Result<bool> {
        let _gate = self.claim_admission().await?;
        anyhow::ensure!(!self.agent_queue.suspended(), "the system is shutting down");
        // A stop of the execution, which cancels its restore, takes this lock
        // too, so the restore it finds stays decided.
        let connections = self.executions.connections().await;
        // The agent's turns count again before it runs, and it reports its
        // own.
        let protected = match &admitted {
            Some(admitted) => self.restore_awaited(id, &admitted.protection).await,
            None => self.agent_overload(id).await.is_some(),
        };
        let restarting = self.restart_requested(id).await;
        if restarting {
            self.resume_restarted(daemon, id).await?;
        } else if protected {
            self.forget_resumed_stop(id).await?;
        }
        let stop = connections
            .stop_channel(id)
            .ok_or_else(|| anyhow::anyhow!("execution disconnected"))?;
        let resumed = connections
            .with_agents(|agents| {
                let agent = agents
                    .get_mut(id)
                    .ok_or_else(|| anyhow::anyhow!("agent no longer exists"))?;
                if !protected && !restarting {
                    return Ok(None);
                }
                stop.send(false)?;
                agent.started = Instant::now();
                anyhow::Ok(Some((
                    agent.name.clone(),
                    (agent.workspace.clone(), agent.workspace_id.clone()),
                    restarting,
                )))
            })
            .await?;
        drop(connections);
        let Some((name, (workspace, workspace_id), restarting)) = resumed else {
            return Ok(false);
        };
        if restarting {
            return Ok(true);
        }
        let cause = match admitted.map(|admitted| admitted.grant) {
            Some(Grant::Update) => "for an update",
            Some(Grant::Queue) => "from the agent queue",
            _ => "after sustained healthy readings",
        };
        self.follow_up(
            daemon,
            FollowUps::notify_space(
                &workspace,
                &workspace_id,
                AlertKind::AgentResumed,
                format!("Restoring {name} {cause}"),
            ),
        )
        .await;
        Ok(true)
    }

    pub async fn queue_agent_restore(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
    ) -> anyhow::Result<()> {
        let (name, workspace_id) = self
            .executions
            .with_agent(id, |agent| (agent.name.clone(), agent.workspace_id.clone()))
            .await
            .ok_or_else(|| anyhow::anyhow!("agent no longer exists"))?;
        self.queue_restore(daemon, id, &name, &workspace_id).await
    }

    pub async fn admit_agent_restore(
        &self,
        daemon: &dyn Daemon,
        link: &RestoreLink<'_>,
        workspace_id: &SpaceId,
    ) -> anyhow::Result<Grant> {
        loop {
            let grant = self.await_restore_admission(link).await?;
            if self
                .confirm_restore(daemon, link.execution(), workspace_id, grant)
                .await?
            {
                return Ok(grant);
            }
        }
    }

    /// A replaced worktree never receives the agent.
    pub async fn verify_restore_space(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> anyhow::Result<()> {
        use crate::state::WorkspaceState;
        let selector = SpaceSelector::id(id);
        loop {
            match daemon.spaces().space(&selector).await?.into_workspace() {
                Ok(workspace) if workspace.state == WorkspaceState::Updating => {
                    let worktree = &workspace.repository.worktree.id;
                    self.await_unreserved(daemon, worktree).await?;
                }
                Ok(workspace) => {
                    daemon.lifecycles().verify_worktree(&workspace).await?;
                    anyhow::ensure!(
                        workspace.state == WorkspaceState::Ready,
                        "workspace is no longer ready for agent recovery"
                    );
                    return Ok(());
                }
                Err(space) => return daemon.chats().checkout_path(&space).await.map(drop),
            }
        }
    }

    /// A stop or reload since healthy readings admitted it revokes it, since
    /// they no longer hold, and returns it to its place; an update's admission
    /// holds.
    pub async fn confirm_restore(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        workspace_id: &SpaceId,
        grant: Grant,
    ) -> anyhow::Result<bool> {
        self.verify_restore_space(daemon, workspace_id).await?;
        let current = !crate::idle_wakes::sleep::manual(&self.store.state(), workspace_id)
            && match grant {
                Grant::Update | Grant::Queue => true,
                Grant::Recovery(epoch) => self.overload_recovery.epoch() == epoch,
            };
        if !current {
            self.requeue_restore(id).await?;
        }
        Ok(current)
    }

    /// An agent whose wrapper waits over its link to restore it, every process
    /// of it proven stopped, runs nothing. Until that proof its load may still
    /// show.
    pub async fn agent_executions(
        &self,
        daemon: &dyn Daemon,
    ) -> std::collections::HashMap<ExecutionId, (SpaceId, Activity)> {
        let waiting = self.agent_queue.restore_links();
        let agents: Vec<(ExecutionId, SpaceId, std::time::Duration)> = self
            .executions
            .with_agents(|agents| {
                agents
                    .iter()
                    .map(|(id, agent)| {
                        (
                            id.clone(),
                            agent.workspace_id.clone(),
                            agent.started.elapsed(),
                        )
                    })
                    .collect()
            })
            .await;
        agents
            .into_iter()
            .map(|(id, workspace, age)| {
                let activity = if waiting.contains(&id) {
                    Activity::Stopped
                } else {
                    // An agent counts at its base, without the commands its
                    // space runs, which take admission of their own.
                    Activity::Running {
                        age,
                        memory: daemon
                            .spaces()
                            .workspace_usage(&workspace)
                            .map(|usage| usage.agent_memory_bytes()),
                    }
                };
                (id, (workspace, activity))
            })
            .collect()
    }

    pub async fn caller_agent(
        &self,
        caller: &shoal_daemon_base::callers::Caller,
    ) -> Option<CallerAgent> {
        let execution = caller.execution.as_ref()?;
        if let Some(own) = self.execution_agent(&execution.id).await {
            return Some(own);
        }
        self.execution_agent(execution.agent_execution.as_ref()?)
            .await
    }

    /// Read from the record when the agent is not tracked, as when a command it
    /// ran reattaches first after a restart.
    async fn execution_agent(&self, id: &ExecutionId) -> Option<CallerAgent> {
        let tracked = self
            .executions
            .with_agent(id, |agent| (agent.name.clone(), agent.workspace_id.clone()))
            .await;
        let (name, space_id) = match tracked {
            Some(tracked) => tracked,
            None => self.recorded_agent(id).await?,
        };
        Some(CallerAgent {
            execution: id.to_owned(),
            name: name.normalized(),
            space_id,
        })
    }

    async fn recorded_agent(&self, id: &ExecutionId) -> Option<(crate::agent::Agent, SpaceId)> {
        let recorded = shoal_store::find_execution(&self.store.state(), id);
        let recorded = recorded.map(|execution| {
            execution.and_then(|execution| Some((execution.agent?, execution.space_id)))
        });
        recorded.unwrap_or_else(|error| {
            log!("agent of execution {id} unreadable: {error:#}");
            None
        })
    }

    pub async fn agent_name(&self, execution: &ExecutionId) -> Option<crate::agent::Agent> {
        self.executions
            .with_agent(execution, |agent| agent.name.clone())
            .await
    }

    pub async fn running_agent_workspaces(&self) -> Vec<SpaceId> {
        let mut workspaces: Vec<_> = self
            .executions
            .with_agents(|agents| {
                agents
                    .values()
                    .filter(|agent| agent.running())
                    .map(|agent| agent.workspace_id.clone())
                    .collect()
            })
            .await;
        workspaces.sort();
        workspaces.dedup();
        workspaces
    }

    pub async fn recorded_agent_spaces(&self) -> anyhow::Result<HashSet<SpaceId>> {
        let agents = shoal_store::agent_executions(&self.store.state());
        Ok(agents.into_keys().collect())
    }

    /// Tries once: an agent picked idle that started a turn since changes its
    /// place in the whole stop order, which the caller reads again.
    pub async fn stop_agent_for_overload(
        &self,
        daemon: &dyn Daemon,
        pressure: Pressure,
        (order, stop): (&StopOrder, &Stop),
        turns: &HashMap<ExecutionId, Turn>,
    ) -> AgentStop {
        let protection = Protection::load(pressure);
        let chosen: Vec<Stop> = (order.with_agents_below(stop).into_iter())
            .filter(|stop| stop.agent().is_some())
            .cloned()
            .collect();
        let (stopped, raced) = self
            .stop_agents_in(daemon, order, &chosen, &protection, turns)
            .await;
        let outcome = match (stopped.is_empty(), raced) {
            (false, _) => AgentStop::Stopped,
            (true, true) => AgentStop::Raced,
            (true, false) => AgentStop::NotStopped,
        };
        self.settle_stops(&stopped);
        outcome
    }

    pub async fn stop_agents_for_disk_space(
        &self,
        daemon: &dyn Daemon,
        protection: &Protection,
    ) -> Vec<StoppedAgent> {
        self.stop_agents(daemon, protection, Select::All).await
    }

    async fn stop_agents(
        &self,
        daemon: &dyn Daemon,
        protection: &Protection,
        select: Select,
    ) -> Vec<StoppedAgent> {
        let turns = self.protection_turns().await;
        self.stop_agents_by_turn(daemon, protection, select, turns)
            .await
    }

    pub async fn protection_turns(&self) -> HashMap<ExecutionId, Turn> {
        self.agent_turns().await.unwrap_or_else(|error| {
            log!("agent turns unavailable to protection: {error:#}");
            HashMap::new()
        })
    }

    /// One picked idle stops only while no turn started since `turns` were
    /// read, so `select` picks again by the turns read then, a few times at
    /// most. An agent that does not stop keeps every agent above it running.
    pub async fn stop_agents_by_turn(
        &self,
        daemon: &dyn Daemon,
        protection: &Protection,
        select: Select,
        mut turns: HashMap<ExecutionId, Turn>,
    ) -> Vec<StoppedAgent> {
        let mut stopped = Vec::new();
        for _ in 0..PROTECTION_CHOICES {
            let (agents, raced) = self.stop_chosen(daemon, protection, select, &turns).await;
            stopped.extend(agents);
            if !raced {
                break;
            }
            turns = self.protection_turns().await;
        }
        self.settle_stops(&stopped);
        stopped
    }

    async fn stop_chosen(
        &self,
        daemon: &dyn Daemon,
        protection: &Protection,
        select: Select,
        turns: &HashMap<ExecutionId, Turn>,
    ) -> (Vec<StoppedAgent>, bool) {
        let (order, chosen) = self.choose_stops(daemon, select, turns).await;
        self.stop_agents_in(daemon, &order, &chosen, protection, turns)
            .await
    }

    /// An agent that does not stop keeps every agent above it running.
    async fn stop_agents_in(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        order: &StopOrder,
        chosen: &[Stop],
        protection: &Protection,
        turns: &HashMap<ExecutionId, Turn>,
    ) -> (Vec<StoppedAgent>, bool) {
        let mut stopped = Vec::new();
        let mut raced = false;
        let mut kept: Vec<&SpaceId> = Vec::new();
        for stop in chosen {
            let (Some(id), Some(space)) = (stop.agent(), &stop.space) else {
                continue;
            };
            if kept.iter().any(|kept| order.is_below(kept, space)) {
                continue;
            }
            let turn = turns.get(id).copied();
            match self.protect(daemon, id, protection, turn, None).await {
                Some(agent) => stopped.push(agent),
                None => {
                    raced |= turn.is_some_and(|turn| turn.idle());
                    kept.push(space);
                }
            }
        }
        (stopped, raced)
    }

    fn settle_stops(&self, stopped: &[StoppedAgent]) {
        if !stopped.is_empty() {
            self.overload_recovery.reset();
        }
    }

    async fn choose_stops(
        &self,
        daemon: &dyn Daemon,
        select: Select,
        turns: &HashMap<ExecutionId, Turn>,
    ) -> (StopOrder, Vec<Stop>) {
        let order = self.stop_order(daemon, turns).await;
        let stops: Vec<Stop> = match select {
            Select::One => (order.stops().iter())
                .find(|stop| stop.agent().is_some() && self.frees(daemon, stop))
                .map(|stop| order.with_agents_below(stop))
                .unwrap_or_default(),
            Select::All => order.stops().iter().collect(),
        }
        .into_iter()
        .filter(|stop| stop.agent().is_some())
        .cloned()
        .collect();
        (order, stops)
    }

    /// Saves the recovery handoff, then records the stop and delivers it. A
    /// stop recorded or delivered meanwhile keeps the agent from this one, and
    /// so does a turn that started since one chosen idle, or for a stop the
    /// user keeps the agent from, their interaction with it since it was
    /// `interacted`.
    pub async fn protect(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        protection: &Protection,
        chosen: Option<Turn>,
        interacted: Option<stops::Interacted>,
    ) -> Option<StoppedAgent> {
        let turn = chosen.map(|turn| turn.state);
        let between = (chosen.filter(Turn::idle)).map(|turn| stops::Between {
            turn: turn.generation,
            interacted,
        });
        let stopped = self.stop_target(id, protection, turn).await?;
        // Nothing presses an idle stop, so it waits for a record that
        // restores the agent.
        let handoff = stops::Handoff {
            cause: &protection.cause,
            turn,
            for_load: protection.follows_overload_recovery(),
            required: protection.is_idle(),
        };
        match (self.decide_stop(daemon, id, &stopped.protection, between, handoff)).await {
            Ok(()) => Some(stopped),
            // The disk signal stops the agent with its restore, which a stop
            // request would cancel.
            Err(error)
                if error.is::<stops::Unrecorded>()
                    && self.agent_queue.signals_disk_stop(protection) =>
            {
                log!("{} stops on the disk signal: {error:#}", stopped.name);
                Some(stopped)
            }
            // Load and disk space press, so a store that cannot record the
            // stop, as on a full disk, does not keep the agent running.
            Err(error) if error.is::<stops::Unrecorded>() && !protection.is_idle() => {
                self.stop_unrecorded(daemon, stopped, &error).await
            }
            Err(error) => {
                let (name, cause) = (&stopped.name, &protection.cause);
                log!("{name} not stopped for {cause}: {error:#}");
                None
            }
        }
    }

    async fn stop_unrecorded(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        stopped: StoppedAgent,
        error: &anyhow::Error,
    ) -> Option<StoppedAgent> {
        let (name, cause) = (&stopped.name, &stopped.protection.cause);
        log!("{name} stops for {cause} without automatic restore: {error:#}");
        let request = crate::executions::StopRequest::unrecorded(cause);
        let connections = self.executions.connections().await;
        let asked = match self
            .request_stop(daemon, &connections, &stopped.id, &request)
            .await
        {
            Err(error) if connections.is_connected(&stopped.id) => {
                log!("{name} stops without its stop recorded: {error:#}");
                (self.executions)
                    .with_agent(&stopped.id, |agent| agent.unrecorded_stop = Some(request))
                    .await;
                connections.ask_to_stop(&stopped.id).await.map(|()| true)
            }
            asked => asked,
        };
        match asked {
            Ok(true) => Some(stopped),
            Ok(false) => None,
            Err(error) => {
                log!("{name} not stopped for {cause}: {error:#}");
                None
            }
        }
    }

    async fn stop_target(
        &self,
        id: &ExecutionId,
        protection: &Protection,
        turn: Option<AgentState>,
    ) -> Option<StoppedAgent> {
        (self.executions)
            .with_agent(id, |agent| StoppedAgent {
                id: id.clone(),
                name: agent.name.clone(),
                workspace: agent.workspace.clone(),
                workspace_id: agent.workspace_id.clone(),
                protection: restored_after(protection, turn),
            })
            .await
    }

    /// Only the stop recorded saves a handoff, so one that loses leaves the
    /// winner's. The runs of its space outlive the clients it ran to follow
    /// them, and a delivered stop sends it the results it missed.
    async fn decide_stop(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        id: &ExecutionId,
        protection: &Protection,
        between: Option<stops::Between>,
        handoff: stops::Handoff<'_>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.record_agent_stop(id, protection, between).await?,
            "it is stopped already or no longer idle in the turn it was chosen in"
        );
        // Keep the runs before the stop ends the clients that follow them.
        let kept = self.keep_runs_for_stop(id).await;
        let delivered = self.deliver_stop(daemon, id, handoff).await;
        match delivered {
            Ok(()) => self.send_missed_results(daemon, id).await,
            Err(_) => {
                self.release_runs(kept).await;
                self.forget_agent_stop(id).await;
            }
        }
        delivered
    }

    pub async fn done_cancels_restore(
        &self,
        daemon: &dyn Daemon,
        workspace_id: &SpaceId,
        protection: &Protection,
    ) -> anyhow::Result<bool> {
        Ok(protection.ends_with_assignment()
            && daemon
                .completions()
                .completion(workspace_id)
                .await?
                .is_some())
    }
}

pub(crate) const PROTECTION_CHOICES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentStop {
    Stopped,
    Raced,
    NotStopped,
}

#[derive(Clone, Copy)]
pub enum Select {
    One,
    All,
}

/// The wait holds the stop it restores after, which the store may have failed
/// to record.
pub struct AdmittedRestore {
    pub grant: Grant,
    pub protection: Protection,
}

pub struct StoppedAgent {
    pub id: ExecutionId,
    pub name: crate::agent::Agent,
    pub workspace: SpaceName,
    workspace_id: SpaceId,
    protection: Protection,
}

pub(crate) fn restored_after(protection: &Protection, turn: Option<AgentState>) -> Protection {
    Protection {
        between_turns: protection.between_turns || turn == Some(AgentState::Idle),
        ..protection.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pause {
    Paused,
    Unproven(String),
}

async fn await_process_proof<F>(patience: Duration, mut probe: impl FnMut() -> F) -> Option<String>
where
    F: std::future::Future<Output = Option<String>>,
{
    let deadline = tokio::time::Instant::now() + patience;
    loop {
        let issue = probe().await;
        if issue.is_none() || tokio::time::Instant::now() >= deadline {
            return issue;
        }
        tokio::time::sleep(timing::WORKSPACE_STOP_POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod process_proof_tests;
