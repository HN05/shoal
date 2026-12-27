//! The daemon's agents: their executions, the agent queue, their stops,
//! restores and protection, and what their hooks report. [`Agents`] holds what
//! they keep in memory and offers their operations; [`daemon`] is what they
//! need of the rest of the daemon.
use shoal_core::host_readings::HostReadings;
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::operations::Operations;
use shoal_daemon_base::slow_record::SlowRecord;
use std::{collections::HashMap, sync::Arc};

use shoal_ids::execution_ids::ExecutionId;

use shoal_core::{
    agents, ai, caches, config, env, execution, fsutil, hooks, installed, paths, process, refusal,
    shoal_dirs, tmp_dirs, workers,
};
use shoal_daemon_base::{
    config_state::ConfigState, file_access::FileAccess, gates::Gates, log,
    notifications::Notifications, signals::Signals,
};
use shoal_forge_types as forge;
use shoal_protocol::{agent, model, paths::Paths, protocol, state, time, validate};
use shoal_store::Store;
use shoal_terminal as terminal;

pub use migrations::SCHEMA;

pub mod agent_operations;
pub mod agent_settings;
pub mod alerting;
pub mod away;
pub mod busy_cpu;
pub mod cache_claims;
pub mod caffeine;
pub mod capacity;
pub mod command_waits;
pub mod control;
pub mod daemon;
pub mod engagement;
pub mod execution_connection;
pub mod execution_recovery;
pub mod executions;
pub mod failed_wakes;
pub mod first_turns;
pub mod follow_ups;
pub mod handed_runs;
pub mod idle_wakes;
pub mod keep_awake;
mod kind_references;
pub mod lease_holders;
pub mod long_run_alerts;
pub mod lost_reports;
pub mod machine_sleep;
mod measurements;
pub mod memory_pressure;
pub mod messages;
mod migrations;
mod moving;
pub mod oom_kills;
#[cfg(target_os = "linux")]
pub mod oom_scores;
pub mod outdated_wrappers;
pub mod outside_memory;
pub mod overload;
pub mod overload_recovery;
pub mod own_agents;
pub mod pause;
mod place_labels;
pub mod place_watchers;
pub mod places;
pub mod profile_switches;
pub mod program_status;
pub mod proxy_retries;
pub mod queue;
pub mod queued_starts;
mod reliefs;
pub mod reopening;
mod replacements;
pub mod restart_recovery;
pub mod restarts;
pub mod resumes;
pub mod saved_agents;
pub mod session_names;
pub mod sessions;
pub mod shown_spaces;
pub mod shutdown_stop;
pub mod space_waits;
#[cfg(test)]
mod specs;
pub mod stalls;
#[cfg(test)]
mod stand_in;
pub mod stopped_work;
pub mod subagents;
pub mod trust;
pub mod turn_retry;
pub mod turn_state;
pub mod turns;
pub mod upstream_limits;
mod usage;
pub mod wake_timers;
pub mod warnings;

/// The agents' service, which `Manager` holds.
pub struct Agents {
    store: Store,
    gates: Arc<Gates>,
    /// The slow units of work the daemon keeps, which this service's
    /// units join.
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    signals: Arc<Signals>,
    notifications: Arc<Notifications>,
    file_access: Arc<FileAccess>,
    operations: Arc<Operations>,
    paths: Paths,
    /// The Python package's modules that the CLI generates, which each
    /// agent's start installs.
    python: Arc<shoal_core::python::CommandModules>,
    /// What the inventories of this user's processes remember.
    inventories: crate::process::identity::Inventories,
    records: Arc<dyn daemon::Records>,
    /// The removals under way, which the records of new work read.
    removals: Arc<dyn daemon::Removals>,
    alerts: Arc<dyn daemon::AlertRecords>,
    completions: Arc<dyn daemon::CompletionRecords>,
    /// When each space's agent state was last reported.
    report_times: lost_reports::ReportTimes,
    /// The time runs of agent messages settle by.
    settle_clock: messages::SettleClock,
    /// The executions the daemon tracks and the agents they run.
    executions: executions::Executions,
    /// The restarts of agents the daemon took, and the line of sequential
    /// ones.
    restarts: restarts::Restarts,
    /// The hosts whose sessions the places of agents run in.
    session_hosts: Vec<Arc<dyn shoal_terminal::sessions::Host>>,
    /// Held through a stop before a shutdown; true once one finished, until
    /// a system shutdown is cancelled, so later ones leave the work alone.
    shutdown_stopped: tokio::sync::Mutex<bool>,
    /// The busy CPU the overload monitor reads for job admission.
    busy_cpu: busy_cpu::BusyCpu,
    memory_judged: memory_pressure::Judged,
    /// What the agent queue keeps in memory.
    agent_queue: queue::AgentQueue,
    agent_time: queue::demand::LatestAgentTime,
    /// Whether the user is away, as `keep_awake` acts on it.
    presences: away::Presences,
    /// The user's caffeine, a `keep_awake` level in effect whatever the
    /// config says.
    caffeine: caffeine::Caffeinated,
    /// The caffeine the keep-awake loop last applied.
    applied: keep_awake::Applied,
    /// Whether the machine goes to sleep.
    machine_sleep: machine_sleep::MachineSleep,
    /// When agents protection stopped may start again.
    overload_recovery: overload_recovery::OverloadRecovery,
    /// The retry each proxied execution's proxy waits to make.
    proxy_retries: std::sync::Mutex<HashMap<ExecutionId, proxy_retries::ProxyRetry>>,
    /// The connected executions whose agents' turns an interrupt cancels.
    turn_cancels: execution_connection::turn_cancels::TurnCancels,
    /// The limits proxied executions' proxies found their upstreams under,
    /// which a turn retry's write reads.
    upstream_limits: Arc<std::sync::Mutex<upstream_limits::standing::Limits>>,
    /// The profiles whose last launch failed, which ranked launches pass
    /// over.
    failed_profiles: queue::profiles::FailedProfiles,
    /// The spaces whose agents hold the user's messages until a usage
    /// limit lifts.
    user_holds: profile_switches::UserHolds,
    /// What this machine shares of its upstream limits with the hub's other
    /// machines, and what the hub told of theirs.
    shared_limits: Arc<shoal_daemon_base::shared_limits::SharedLimits>,
    /// Where admission and overload protection read the machine.
    host: HostReadings,
    /// The processes that hold this daemon run's claims on saved work.
    claimants: saved_agents::claims::Claimants,
    /// The clients that follow the runs callers handed to runners.
    handed_runs: handed_runs::Followers,
}

impl Agents {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the agents share with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        signals: Arc<Signals>,
        notifications: Arc<Notifications>,
        file_access: Arc<FileAccess>,
        operations: Arc<Operations>,
        paths: Paths,
        python: Arc<shoal_core::python::CommandModules>,
        inventories: crate::process::identity::Inventories,
        shared_limits: Arc<shoal_daemon_base::shared_limits::SharedLimits>,
        records: Arc<dyn daemon::Records>,
        removals: Arc<dyn daemon::Removals>,
        alerts: Arc<dyn daemon::AlertRecords>,
        restart_failures: restarts::failures::Failures,
        completions: Arc<dyn daemon::CompletionRecords>,
        session_hosts: Vec<Arc<dyn shoal_terminal::sessions::Host>>,
        host: HostReadings,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            claims,
            config,
            signals,
            notifications,
            file_access,
            operations,
            paths,
            python,
            inventories,
            records,
            removals,
            alerts,
            completions,
            report_times: Default::default(),
            settle_clock: Default::default(),
            executions: Default::default(),
            restarts: restarts::Restarts::new(restart_failures),
            session_hosts,
            shutdown_stopped: Default::default(),
            busy_cpu: Default::default(),
            memory_judged: Default::default(),
            agent_queue: Default::default(),
            agent_time: Default::default(),
            presences: Default::default(),
            caffeine: Default::default(),
            applied: Default::default(),
            machine_sleep: Default::default(),
            overload_recovery: Default::default(),
            proxy_retries: Default::default(),
            turn_cancels: Default::default(),
            upstream_limits: Default::default(),
            failed_profiles: Default::default(),
            user_holds: Default::default(),
            shared_limits,
            host,
            claimants: Default::default(),
            handed_runs: Default::default(),
        }
    }

    pub fn host(&self) -> &HostReadings {
        &self.host
    }

    /// Forget the order and times of the state reports of the space `id`,
    /// which is gone.
    pub fn forget_reports(&self, id: &shoal_ids::space_ids::SpaceId) {
        self.report_times.forget(id);
    }

    /// The executions recorded in the space `id`.
    pub async fn space_executions(
        &self,
        id: &shoal_ids::space_ids::SpaceId,
    ) -> anyhow::Result<Vec<model::Execution>> {
        let id = id.to_owned();
        shoal_store::executions(&self.store.state(), &id)
    }

    /// The executions the daemon tracks and the agents they run.
    pub fn executions(&self) -> &executions::Executions {
        &self.executions
    }

    /// The proxy retries each execution's agent reported.
    #[cfg(any(test, feature = "test-support"))]
    pub fn proxy_retries(
        &self,
    ) -> &std::sync::Mutex<HashMap<ExecutionId, proxy_retries::ProxyRetry>> {
        &self.proxy_retries
    }

    /// The upstream limits executions' agents reported.
    #[cfg(any(test, feature = "test-support"))]
    pub fn upstream_limits(&self) -> &std::sync::Mutex<upstream_limits::standing::Limits> {
        &self.upstream_limits
    }

    /// What this machine shares of its upstream limits with the hub's
    /// other machines, and what the hub told of theirs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn shared_limits(&self) -> &shoal_daemon_base::shared_limits::SharedLimits {
        &self.shared_limits
    }

    /// Replace the hosts whose sessions agents run in, as a test injects.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_session_hosts(&mut self, hosts: Vec<Arc<dyn shoal_terminal::sessions::Host>>) {
        self.session_hosts = hosts;
    }

    /// The queue of agents waiting for admission.
    pub fn agent_queue(&self) -> &queue::AgentQueue {
        &self.agent_queue
    }

    /// Held while the daemon stops every agent for a shutdown or its exit.
    pub fn shutdown_stopped(&self) -> &tokio::sync::Mutex<bool> {
        &self.shutdown_stopped
    }

    /// The busy CPU the overload monitor reads for job admission.
    pub fn busy_cpu(&self) -> &busy_cpu::BusyCpu {
        &self.busy_cpu
    }

    /// When agents protection stopped may start again.
    pub fn overload_recovery(&self) -> &overload_recovery::OverloadRecovery {
        &self.overload_recovery
    }

    /// Admit an agent to the space `selector` names, unless it converts.
    /// The claim, held until the agent is tracked, keeps a workspace from
    /// becoming a chat, or another agent tool's switch from being recorded,
    /// meanwhile.
    pub async fn admit_agent(
        &self,
        daemon: &dyn daemon::Daemon,
        selector: &shoal_protocol::space_names::SpaceSelector,
    ) -> anyhow::Result<shoal_daemon_base::claims::Claim> {
        let space = daemon.spaces().space(selector).await?;
        let admitted = self.claims.agent_admission(&space.id).await?;
        daemon.conversions().ensure_takes_agents(selector).await?;
        Ok(admitted)
    }

    /// The clock runs of agent messages settle by.
    pub fn settle_clock(&self) -> &messages::SettleClock {
        &self.settle_clock
    }
}

#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
#[cfg(test)]
shoal_core::prepare_test_process!();
