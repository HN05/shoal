//! The daemon's agents: their executions, the agent queue, their stops,
//! restores and protection, and what their hooks report. [`Agents`] offers
//! their operations; [`daemon`] is what they need of the rest of the daemon.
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

pub struct Agents {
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
    records: Arc<dyn daemon::Records>,
    removals: Arc<dyn daemon::Removals>,
    alerts: Arc<dyn daemon::AlertRecords>,
    completions: Arc<dyn daemon::CompletionRecords>,
    report_times: lost_reports::ReportTimes,
    settle_clock: messages::SettleClock,
    executions: executions::Executions,
    restarts: restarts::Restarts,
    session_hosts: Vec<Arc<dyn shoal_terminal::sessions::Host>>,
    /// Held through a stop before a shutdown; true once one finished, until
    /// a system shutdown is cancelled, so later ones leave the work alone.
    shutdown_stopped: tokio::sync::Mutex<bool>,
    busy_cpu: busy_cpu::BusyCpu,
    memory_judged: memory_pressure::Judged,
    agent_queue: queue::AgentQueue,
    agent_time: queue::demand::LatestAgentTime,
    presences: away::Presences,
    caffeine: caffeine::Caffeinated,
    applied: keep_awake::Applied,
    machine_sleep: machine_sleep::MachineSleep,
    overload_recovery: overload_recovery::OverloadRecovery,
    proxy_retries: std::sync::Mutex<HashMap<ExecutionId, proxy_retries::ProxyRetry>>,
    turn_cancels: execution_connection::turn_cancels::TurnCancels,
    upstream_limits: Arc<std::sync::Mutex<upstream_limits::standing::Limits>>,
    failed_profiles: queue::profiles::FailedProfiles,
    user_holds: profile_switches::UserHolds,
    shared_limits: Arc<shoal_daemon_base::shared_limits::SharedLimits>,
    host: HostReadings,
    claimants: saved_agents::claims::Claimants,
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

    pub fn forget_reports(&self, id: &shoal_ids::space_ids::SpaceId) {
        self.report_times.forget(id);
    }

    pub async fn space_executions(
        &self,
        id: &shoal_ids::space_ids::SpaceId,
    ) -> anyhow::Result<Vec<model::Execution>> {
        let id = id.to_owned();
        shoal_store::executions(&self.store.state(), &id)
    }

    pub fn executions(&self) -> &executions::Executions {
        &self.executions
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn proxy_retries(
        &self,
    ) -> &std::sync::Mutex<HashMap<ExecutionId, proxy_retries::ProxyRetry>> {
        &self.proxy_retries
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn upstream_limits(&self) -> &std::sync::Mutex<upstream_limits::standing::Limits> {
        &self.upstream_limits
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn shared_limits(&self) -> &shoal_daemon_base::shared_limits::SharedLimits {
        &self.shared_limits
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_session_hosts(&mut self, hosts: Vec<Arc<dyn shoal_terminal::sessions::Host>>) {
        self.session_hosts = hosts;
    }

    pub fn agent_queue(&self) -> &queue::AgentQueue {
        &self.agent_queue
    }

    pub fn shutdown_stopped(&self) -> &tokio::sync::Mutex<bool> {
        &self.shutdown_stopped
    }

    pub fn busy_cpu(&self) -> &busy_cpu::BusyCpu {
        &self.busy_cpu
    }

    pub fn overload_recovery(&self) -> &overload_recovery::OverloadRecovery {
        &self.overload_recovery
    }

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
