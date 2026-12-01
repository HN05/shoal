//! What a demo's preset needs before it starts: its ports reserved and its
//! simulator leased, as the variables its command receives.
use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use shoal_daemon_base::allocation::Allocation;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::gates::Gates;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{PORT, Preset, SIM_UDID};
use shoal_protocol::model::PortRequest;
use shoal_protocol::sim::{SimRequest, Simulator};

use super::changes::{Client, hung_up};
use super::choice::Chosen;
use crate::{
    config::repo::ConflictPolicy,
    daemon::{Daemon, Reserved},
};

/// The workspace's lease `shoal acquire sim` takes by default, so the demo
/// shows the device the agent installed on.
const SIM_LEASE: &str = "default";

/// How often a start that waits for a busy simulator asks for it again,
/// which keeps its place in the simulators' queue as every queued lease
/// request does.
const SIMULATOR_RETRY: Duration = Duration::from_secs(1);

/// What a start reserves for the demo it starts in a workspace, as
/// `caller` reserves it.
pub(super) struct Provider<'a> {
    pub daemon: &'a dyn Daemon,
    pub caller: Option<&'a Caller>,
    /// What each reservation holds an operation of while it runs, and a
    /// queued wait for a simulator releases.
    pub gates: &'a Gates,
    pub workspace: &'a SpaceId,
    /// Ends a queued wait for a simulator once the client hangs up.
    pub client: Client,
}

impl Provider<'_> {
    /// The variables `chosen`'s preset gives its command, once its ports
    /// are reserved and its simulator leased, waiting for a busy simulator
    /// when `queue`.
    pub(super) async fn provide(
        &self,
        chosen: &Chosen,
        queue: bool,
    ) -> Result<Allocation<BTreeMap<String, String>>> {
        let ports = match self.reserve_ports(chosen).await? {
            Allocation::Granted(ports) => ports,
            Allocation::Busy(message) => return Ok(Allocation::Busy(message)),
            Allocation::Approval(request) => return Ok(Allocation::Approval(request)),
        };
        let given = match chosen.demo.preset {
            Some(Preset::Server | Preset::Web) => ports
                .first()
                .map(|port| (PORT.to_owned(), port.to_string())),
            Some(Preset::Simulator) => match self.lease_simulator(&chosen.name, queue).await? {
                Allocation::Granted(sim) => {
                    let udid = sim.udid.context("the leased simulator has no UDID")?;
                    Some((SIM_UDID.to_owned(), udid))
                }
                Allocation::Busy(message) => return Ok(Allocation::Busy(message)),
                Allocation::Approval(request) => return Ok(Allocation::Approval(request)),
            },
            None => None,
        };
        Ok(Allocation::Granted(given.into_iter().collect()))
    }

    /// Reserve each port `chosen` names, taking another free port when the
    /// configured one is in use, since a demo needs a port, not that
    /// number.
    async fn reserve_ports(&self, chosen: &Chosen) -> Result<Allocation<Vec<u16>>> {
        let _operation = self.gates.operation().await;
        let mut ports = Vec::new();
        for name in chosen.port_names() {
            let request = PortRequest {
                port: None,
                env_var: None,
                reason: None,
                on_conflict: Some(ConflictPolicy::Auto),
            };
            let reserved = (self.daemon.ports())
                .reserve_port(self.workspace, name.clone(), request, self.caller)
                .await?;
            match reserved {
                Reserved::Port(port) => ports.push(port),
                Reserved::Busy(message) => return Ok(Allocation::Busy(message)),
                Reserved::Approval(request) => return Ok(Allocation::Approval(request)),
                Reserved::Unreserved => bail!("port {name} was not reserved"),
            }
        }
        Ok(Allocation::Granted(ports))
    }

    /// The workspace's simulator for the demo `name`, waiting while it is
    /// busy when `queue`. The daemon gives the demo the lease when an agent
    /// acquired it, so it ends with the demo.
    async fn lease_simulator(&self, name: &str, queue: bool) -> Result<Allocation<Box<Simulator>>> {
        let request = SimRequest {
            reason: Some(format!("Demo {name}")),
            queue,
            ..SimRequest::new(SIM_LEASE.into())
        };
        loop {
            let operation = self.gates.operation().await;
            let leased = (self.daemon.simulators())
                .lease_simulator(self.workspace, request.clone(), self.caller)
                .await?;
            drop(operation);
            match leased {
                Allocation::Busy(_) if queue => {
                    let mut client = self.client.clone();
                    tokio::select! {
                        () = tokio::time::sleep(SIMULATOR_RETRY) => {}
                        () = hung_up(&mut client) => bail!("the client hung up"),
                    }
                }
                leased => return Ok(leased),
            }
        }
    }
}
