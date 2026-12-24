//! Secrets, ports, simulators, resource permits and containers, as
//! `docs/design/leases.md` describes them.
use std::sync::Arc;

use anyhow::Result;
use shoal_core::host_readings::HostReadings;
use shoal_core::{config, env, fsutil, hooks, repository, tools};
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::{callers, gates, log, notifications};
use shoal_daemon_base::{config_state::ConfigState, notifications::Notifications};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::{ApprovalRequest, Target};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_protocol::{model, protocol, state, time, validate};
use shoal_store as store;
use shoal_subprocess as subprocess;
use tokio::sync::{Notify, futures::Notified};

mod acquired_leases;
pub mod allocation;
mod asleep_leases;
pub mod containers;
pub mod daemon;
pub mod held;
mod holders;
mod migrations;
pub mod ports;
mod queue;
pub mod released;
pub mod resources;
mod secrets;
pub mod sim;
mod sleepers;
#[cfg(test)]
mod stand_in;

use daemon::{Daemon, Records};
use gates::Gates;
use model::Workspace;
use store::Store;

pub use migrations::SCHEMA;

pub struct Leases {
    store: Store,
    gates: Arc<Gates>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    records: Arc<dyn Records>,
    host: HostReadings,
    queues: queue::Queues,
    simulator_idle: Notify,
    containers_started: Notify,
}

impl Leases {
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        records: Arc<dyn Records>,
        host: HostReadings,
    ) -> Self {
        Self {
            store,
            gates,
            claims,
            config,
            notifications,
            records,
            host,
            queues: queue::Queues::default(),
            simulator_idle: Notify::new(),
            containers_started: Notify::new(),
        }
    }

    pub fn waiters(&self) -> Vec<(Target, SpaceId)> {
        self.queues.waiters()
    }

    pub fn simulator_idled(&self) -> Notified<'_> {
        self.simulator_idle.notified()
    }

    pub fn containers_started(&self) -> Notified<'_> {
        self.containers_started.notified()
    }

    async fn settings(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<config::Effective> {
        daemon
            .settings()
            .settings(&self.config.current(), workspace)
            .await
    }

    async fn request_approval(&self, request: ApprovalRequest) -> Result<Option<ApprovalRequest>> {
        let records = self.records.clone();
        (self.store)
            .write(move |tx| records.approvals().check_approval(tx, request))
            .await
    }

    async fn workspace_filter(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
    ) -> Result<Option<SpaceId>> {
        match selector {
            Some(selector) => Ok(Some(daemon.spaces().workspace(selector).await?.id)),
            None => Ok(None),
        }
    }

    async fn notify(
        &self,
        daemon: &dyn Daemon,
        (name, id): (&SpaceName, &SpaceId),
        kind: AlertKind,
        message: String,
    ) {
        let about = notifications::About::space(name, id);
        let alert = shoal_daemon_base::alerts::NewAlert::shoal(kind, about, message);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }
}

fn ensure_ready(workspace: &Workspace) -> Result<()> {
    match workspace.state {
        state::WorkspaceState::Ready => Ok(()),
        state => Err(store::not_ready(
            workspace.number,
            &workspace.id,
            &workspace.name,
            state,
        )),
    }
}
