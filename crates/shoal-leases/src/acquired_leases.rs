use shoal_selectors::Selector;
use std::collections::HashSet;

use anyhow::{Result, bail};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;

use crate::{
    Leases,
    callers::Caller,
    daemon::{Daemon, Records},
    log,
    model::Workspace,
    state::WorkspaceState,
    time::UnixTime,
};
use shoal_core::refusal::Reason;
use shoal_daemon_base::claims::ResourcesBusy;
use shoal_protocol::resources::ResourceLease;
use shoal_protocol::sim::Simulator;
use shoal_protocol::{
    acquirers::Acquirer, alerts::AlertKind, demos::Launch, space_names::SpaceSelector,
};
use shoal_store::State;

pub(crate) struct Acquired {
    pub(crate) workspace: SpaceId,
    pub(crate) acquirer: Acquirer,
    pub(crate) held: Held,
}

impl Acquired {
    pub(crate) fn simulator(sim: Simulator) -> Option<Self> {
        Some(Self {
            workspace: sim.workspace_id?,
            acquirer: sim.acquirer,
            held: Held::Simulator {
                name: sim.lease_name?,
            },
        })
    }

    pub(crate) fn permit(lease: ResourceLease) -> Self {
        Self {
            workspace: lease.workspace_id,
            acquirer: lease.acquirer,
            held: Held::Permit {
                pool: lease.pool,
                name: lease.name,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Device {
    Keep,
    /// Keeps its apps and data.
    ShutDown,
    /// The request that holds the simulators' lock allocates next, and may
    /// take this device.
    ForRequest,
}

pub(crate) enum Held {
    Simulator { name: String },
    Containers,
    Permit { pool: String, name: String },
}

impl Held {
    fn release_command(&self, number: impl std::fmt::Display) -> String {
        format!("shoal release {}", self.command_arguments(number))
    }

    pub(crate) fn acquire_command(&self, number: impl std::fmt::Display) -> String {
        format!("shoal acquire {}", self.command_arguments(number))
    }

    fn command_arguments(&self, number: impl std::fmt::Display) -> String {
        match self {
            Self::Simulator { name } => format!("sim --name {name} --space {number}"),
            Self::Containers => format!("containers --space {number}"),
            Self::Permit { pool, name } => {
                format!("resource {pool} --name {name} --space {number}")
            }
        }
    }

    pub(crate) fn running(&self) -> bool {
        matches!(self, Self::Simulator { .. } | Self::Containers)
    }
}

impl std::fmt::Display for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Simulator { name } => write!(f, "simulator lease {name}"),
            Self::Containers => write!(f, "containers"),
            Self::Permit { pool, name } => write!(f, "resource lease {pool}/{name}"),
        }
    }
}

/// The holder that a release Shoal decided on must still find as it frees
/// the lease: its acquirer, and for a sleeper's lease the moment its agent
/// fell asleep, so that an agent that woke since keeps the lease.
#[derive(Debug, Clone)]
pub(crate) struct ExpectedHolder {
    pub(crate) acquirer: Acquirer,
    pub(crate) asleep_since: Option<UnixTime>,
}

impl ExpectedHolder {
    /// Whether the lease that `found` holds in `state` is still this
    /// holder's. A sleep that cannot be read keeps the lease for the next
    /// pass.
    pub(crate) fn holds(
        &self,
        state: &State,
        records: &dyn Records,
        found: Option<&Acquirer>,
    ) -> bool {
        if found != Some(&self.acquirer) {
            return false;
        }
        let Some(since) = self.asleep_since else {
            return true;
        };
        let Some(space) = self.acquirer.agent_space() else {
            return false;
        };
        match records.agents().asleep_since(state, space) {
            Ok(asleep) => asleep == Some(since),
            Err(error) => {
                log!("the lease of {space} stays, since its sleep is unreadable: {error:#}");
                false
            }
        }
    }
}

impl Leases {
    pub async fn acquirer(&self, daemon: &dyn Daemon, caller: &Caller) -> Acquirer {
        if let Some(execution) = caller.execution_id()
            && runs_demo(daemon, execution).await
        {
            return Acquirer::Demo {
                execution_id: execution.to_owned(),
            };
        }
        match daemon.agents().caller_agent(caller).await {
            Some(space_id) => Acquirer::Agent { space_id },
            None => Acquirer::User,
        }
    }

    /// The lease then ends with the demo rather than with the agent that
    /// started it. Fails when no lease holds the demo's device any more, as
    /// when the agent's ended before the demo registered.
    pub async fn give_demo_its_leases(
        &self,
        execution: &ExecutionId,
        workspace: &SpaceId,
        launch: &Launch,
    ) -> Result<()> {
        match (self.give_simulator_to_demo(execution, workspace, launch)).await {
            Ok(true) => Ok(()),
            Ok(false) => bail!("the demo's simulator lease ended before it registered"),
            Err(error) => {
                log!(
                    "the simulator lease of demo {} stays the agent's: {error:#}",
                    launch.name
                );
                Ok(())
            }
        }
    }

    pub async fn release_execution_leases(&self, daemon: &dyn Daemon, id: &ExecutionId) {
        let demo = |acquirer: &Acquirer| match acquirer {
            Acquirer::Demo { execution_id } => execution_id == id,
            _ => false,
        };
        self.release_acquired(daemon, demo).await;
    }

    /// Catches the leases whose workspace was in another lifecycle operation
    /// as their acquirer ended, such as a stop, and those whose end nothing
    /// released at once, such as a cancelled restore.
    pub async fn release_leases_of_ended_executions(&self, daemon: &dyn Daemon) -> Result<()> {
        self.release_ended_leases(daemon, |_| true).await
    }

    pub async fn release_ended_leases_of(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let concerns =
            |lease: &Acquired| lease.workspace == *id || lease.acquirer.agent_space() == Some(id);
        self.release_ended_leases(daemon, concerns).await
    }

    async fn release_ended_leases(
        &self,
        daemon: &dyn Daemon,
        selects: impl Fn(&Acquired) -> bool,
    ) -> Result<()> {
        // The leases first: an acquirer runs before it acquires one, so the
        // acquirers read after hold every lease read here that is live.
        let leases = self.acquired_leases().await?;
        let live = Live {
            executions: daemon.agents().recorded_executions().await?,
            agents: daemon.agents().agent_spaces().await?,
        };
        let ended = leases
            .into_iter()
            .filter(|lease| selects(lease) && live.ended(&lease.acquirer));
        for lease in ended {
            self.release_acquired_lease(daemon, &lease, None, Device::Keep)
                .await;
        }
        Ok(())
    }

    async fn release_acquired(&self, daemon: &dyn Daemon, selects: impl Fn(&Acquirer) -> bool) {
        let leases = match self.acquired_leases().await {
            Ok(leases) => leases,
            Err(error) => {
                log!("acquired leases unreadable, so none was released: {error:#}");
                return;
            }
        };
        for lease in leases.into_iter().filter(|lease| selects(&lease.acquirer)) {
            self.release_acquired_lease(daemon, &lease, None, Device::Keep)
                .await;
        }
    }

    pub(crate) async fn acquired_leases(&self) -> Result<Vec<Acquired>> {
        let permits = self.permit_leases().into_iter();
        let simulators = self.list_simulators(None).into_iter();
        let simulators = simulators.filter_map(Acquired::simulator);
        let projects = self.container_leases().into_iter();
        Ok(permits
            .map(Acquired::permit)
            .chain(simulators)
            .chain(projects)
            .filter(|lease| lease.acquirer != Acquirer::User)
            .collect())
    }

    /// A lease in a workspace that is not ready, or whose resources another
    /// operation holds, waits for the next pass, since a release cannot
    /// overlap them. A failed release hands the lease to the user, so a
    /// failing hook is not retried. A lease taken from an agent asleep since
    /// `asleep_since` stays while the agent no longer sleeps since then.
    pub(crate) async fn release_acquired_lease(
        &self,
        daemon: &dyn Daemon,
        lease: &Acquired,
        asleep_since: Option<UnixTime>,
        device: Device,
    ) -> Option<Workspace> {
        let workspace = match daemon.spaces().workspace_by_id(&lease.workspace).await {
            Ok(workspace) if workspace.state == WorkspaceState::Ready => workspace,
            Ok(_) => return None,
            Err(error) => {
                log!(
                    "{} of workspace {} not released: {error:#}",
                    lease.held,
                    lease.workspace
                );
                return None;
            }
        };
        let selector = SpaceSelector::id(&workspace.id);
        let holder = ExpectedHolder {
            acquirer: lease.acquirer.clone(),
            asleep_since,
        };
        let holder = Some(&holder);
        let released = match &lease.held {
            Held::Simulator { name } => {
                let name = name.clone();
                (self.release_simulator_then(daemon, &selector, name, holder, device)).await
            }
            Held::Containers => {
                self.release_containers_held_by(daemon, &selector, holder)
                    .await
            }
            Held::Permit { pool, name } => {
                let (pool, name) = (pool.clone(), name.clone());
                (self.release_resource_held_by(daemon, &selector, pool, name, holder)).await
            }
        };
        match released {
            Ok(released) => released.then_some(workspace),
            Err(error) if waits(&error) => {
                log!("{} waits for the next pass: {error:#}", lease.held);
                None
            }
            Err(error) => {
                (self.hand_to_user(daemon, &workspace, lease, &error, device)).await;
                None
            }
        }
    }

    async fn hand_to_user(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        lease: &Acquired,
        error: &anyhow::Error,
        device: Device,
    ) {
        let handed = match &lease.held {
            Held::Simulator { name } => {
                (self.give_simulator_to_user_as(&workspace.id, name, device)).await
            }
            Held::Containers => self.give_containers_to_user(&workspace.id).await,
            Held::Permit { pool, name } => {
                (self.give_resource_lease_to_user(&workspace.id, pool, name)).await
            }
        };
        // Shoal tries again on the next pass while the lease stays the agent's.
        let owner = match handed {
            Ok(()) => "it is yours now",
            Err(handover) => {
                log!(
                    "{} stays the {}'s: {handover:#}",
                    lease.held,
                    lease.acquirer.kind()
                );
                "Shoal tries again"
            }
        };
        let message = format!(
            "Releasing {}, which the {} acquired, failed: {error:#}; {owner}, and {} releases it",
            lease.held,
            lease.acquirer.kind(),
            lease.held.release_command(Selector::from(workspace.number)),
        );
        log!("{message}");
        let kind = AlertKind::ReleaseFailed;
        let space = (&workspace.name, &workspace.id);
        self.notify(daemon, space, kind, message).await;
    }
}

/// An execution that cannot be read is taken for none, so its lease falls to
/// the agent that started it.
async fn runs_demo(daemon: &dyn Daemon, execution: &ExecutionId) -> bool {
    daemon
        .demos()
        .runs_demo(execution)
        .await
        .unwrap_or_else(|error| {
            log!("demo of execution {execution} unreadable: {error:#}");
            false
        })
}

fn waits(error: &anyhow::Error) -> bool {
    error.downcast_ref::<ResourcesBusy>().is_some() || Reason::of(error) == Some(Reason::NotReady)
}

struct Live {
    executions: HashSet<ExecutionId>,
    agents: HashSet<SpaceId>,
}

impl Live {
    /// A demo runs nothing between its command's runs, so only its
    /// execution's end ends it.
    fn ended(&self, acquirer: &Acquirer) -> bool {
        match acquirer {
            Acquirer::User => false,
            Acquirer::Agent { space_id } => !self.agents.contains(space_id),
            Acquirer::Demo { execution_id } => !self.executions.contains(execution_id),
        }
    }
}

#[cfg(test)]
mod tests;
