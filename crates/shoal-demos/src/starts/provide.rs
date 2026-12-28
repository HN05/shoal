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

/// The lease `shoal acquire sims` takes by default, so the demo shows the
/// device the agent installed on.
const SIM_LEASE: &str = "default";

/// Asking again keeps the start's place in the simulators' queue, as every
/// queued lease request does.
const SIMULATOR_RETRY: Duration = Duration::from_secs(1);

pub(super) struct Provider<'a> {
    pub daemon: &'a dyn Daemon,
    pub caller: &'a Caller,
    pub gates: &'a Gates,
    pub workspace: &'a SpaceId,
    pub client: Client,
}

impl Provider<'_> {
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

    /// A demo needs a port, not the configured number, so a port in use
    /// gives way to another free one.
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
