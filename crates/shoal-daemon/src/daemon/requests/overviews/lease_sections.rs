use std::collections::HashMap;

use anyhow::{Result, bail};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::model::Space;
use shoal_protocol::protocol::SimulatorMethod;
use shoal_protocol::sections::{LeasedContainers, Leases, MachineLeases, Services, SpaceLeases};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{LeaseKind, Selector};

use super::super::super::{Manager, scope::Caller};
use super::confined;
use crate::protocol::Operation;

/// The reads of the leases that spaces of this machine hold, for `caller`,
/// which was checked to read those spaces.
pub(super) struct LeaseReads<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
}

impl<'a> LeaseReads<'a> {
    pub(super) fn new(manager: &'a Manager, caller: &'a Caller) -> Self {
        Self { manager, caller }
    }

    /// What `space` holds, of the kind `only` or of every kind.
    pub(super) async fn space(
        &self,
        space: &Space,
        only: Option<LeaseKind>,
        services: Services,
    ) -> Result<Leases> {
        let containers = self
            .containers(Some(&space.id), services_read(services, only))
            .await?;
        let requests = self.requests(Some(&space.id)).await?;
        let mut records = self.records(Some(&space.id), containers);
        Ok(records.held_by(space, &requests, only))
    }

    /// What each space of this machine that the caller reads holds. One
    /// that controls every space also sees those no space leases.
    pub(super) async fn machine(
        &self,
        only: Option<LeaseKind>,
        services: Services,
    ) -> Result<MachineLeases> {
        let services = match only {
            Some(LeaseKind::Containers) => services,
            _ => Services::Skipped,
        };
        let containers = self.containers(None, services).await?;
        let requests = self.requests(None).await?;
        let mut records = self.records(None, containers);
        let shown = (self.manager)
            .shown_spaces(self.caller, Question::Read)
            .await?;
        let spaces = (shown.iter())
            .filter(|space| !space.hidden)
            .map(|space| SpaceLeases {
                space: Selector::Space(space.number),
                id: space.id.clone(),
                name: space.name.clone(),
                leases: records.held_by(space, &requests, only),
            })
            .filter(|space| space.leases.each().next().is_some())
            .collect();
        let unleased_simulators = match only {
            None | Some(LeaseKind::Sims) if self.reads_every_simulator().await? => {
                records.unleased()
            }
            _ => Vec::new(),
        };
        Ok(MachineLeases {
            only,
            spaces,
            unleased_simulators,
        })
    }

    /// The requests of the spaces the caller controls. As for the list of
    /// approvals, reading a space does not show what it asks for or why.
    async fn requests(&self, owner: Option<&SpaceId>) -> Result<Vec<ApprovalRequest>> {
        let selector = owner.map(SpaceSelector::id);
        let mut requests = self.manager.shown_approvals(selector.as_ref()).await?;
        if requests.is_empty() {
            return Ok(requests);
        }
        let controlled = (self.manager)
            .shown_spaces(self.caller, Question::Control)
            .await?;
        requests.retain(|asked| controlled.iter().any(|space| space.id == asked.space_id));
        Ok(requests)
    }

    async fn reads_every_simulator(&self) -> Result<bool> {
        let method = SimulatorMethod::SimOverview { workspace: None };
        let Operation::Simulator(SimulatorMethod::SimOverview { workspace }) =
            confined(self.manager, self.caller, method).await?
        else {
            bail!("the simulators' read changed its kind");
        };
        Ok(workspace.is_none())
    }

    fn records(
        &self,
        owner: Option<&SpaceId>,
        containers: HashMap<SpaceId, LeasedContainers>,
    ) -> Records {
        let state = self.manager.store.state();
        Records {
            leases: Leases {
                ports: shoal_leases::ports::records::ports(&state, owner),
                simulators: self.manager.leases.list_simulators(owner),
                resources: self.manager.leases.resources_held_by(owner),
                ..Leases::default()
            },
            containers,
        }
    }

    async fn containers(
        &self,
        owner: Option<&SpaceId>,
        services: Services,
    ) -> Result<HashMap<SpaceId, LeasedContainers>> {
        let leases = &self.manager.leases;
        let projects: Vec<LeasedContainers> = match services {
            Services::Listed => {
                let described = leases.described_projects(self.manager, owner).await;
                described.into_iter().map(Into::into).collect()
            }
            Services::Skipped => (leases.container_projects(owner).into_iter())
                .map(Into::into)
                .collect(),
        };
        Ok((projects.into_iter())
            .map(|held| (held.project.workspace_id.clone(), held))
            .collect())
    }
}

/// None listed for a read of another kind of lease alone.
fn services_read(services: Services, only: Option<LeaseKind>) -> Services {
    match only {
        None | Some(LeaseKind::Containers) => services,
        Some(_) => Services::Skipped,
    }
}

/// The leases recorded for one space or for every one.
struct Records {
    leases: Leases,
    containers: HashMap<SpaceId, LeasedContainers>,
}

impl Records {
    /// What `space` holds of them, with its `requests` for more.
    fn held_by(
        &mut self,
        space: &Space,
        requests: &[ApprovalRequest],
        only: Option<LeaseKind>,
    ) -> Leases {
        let id = &space.id;
        let held = Leases {
            only: None,
            ports: owned(&self.leases.ports, |port| port.workspace_id == *id),
            simulators: owned(&self.leases.simulators, |sim| {
                sim.lease_name.is_some() && sim.workspace_id.as_ref() == Some(id)
            }),
            resources: owned(&self.leases.resources, |lease| lease.workspace_id == *id),
            containers: self.containers.remove(id),
            requests: Vec::new(),
        };
        let held = held.with_requests(requests.iter().filter(|asked| asked.space_id == *id));
        match only {
            Some(kind) => held.of_kind(kind),
            None => held,
        }
    }

    fn unleased(self) -> Vec<shoal_protocol::sim::Simulator> {
        let mut simulators = self.leases.simulators;
        simulators.retain(|sim| sim.workspace_id.is_none());
        simulators
    }
}

fn owned<T: Clone>(every: &[T], owned: impl Fn(&T) -> bool) -> Vec<T> {
    every.iter().filter(|held| owned(held)).cloned().collect()
}

#[cfg(test)]
mod tests;
