use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::{LeaseField, LeaseKind, LeaseNaming, Selector, Value};

use crate::approvals::{ApprovalRequest, DecisionStatus, Specification, Target};
use crate::containers::{ContainerProject, ContainerService, Containers};
use crate::model::PortReservation;
use crate::resources::ResourceLease;
use crate::sim::Simulator;
use crate::space_names::SpaceName;

/// What a space holds, with its requests for more: every kind of lease, or
/// of the kind `only` alone.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Leases {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<LeaseKind>,
    #[serde(default)]
    pub ports: Vec<PortReservation>,
    #[serde(default)]
    pub simulators: Vec<Simulator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub containers: Option<LeasedContainers>,
    /// The permits it holds, those of related repositories among them.
    #[serde(default)]
    pub resources: Vec<ResourceLease>,
    /// Requests for approval of a lease it does not hold yet, and the
    /// secrets it asked for, whose grants are approved requests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<LeaseRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LeasedContainers {
    #[serde(flatten)]
    pub project: ContainerProject,
    /// None where only its record was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<ContainerService>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services_error: Option<String>,
}

/// Whether a read of leases asks the container runtime for the services of
/// a project, which takes a command per project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Services {
    #[default]
    Listed,
    Skipped,
}

impl Services {
    pub fn is_listed(&self) -> bool {
        *self == Self::Listed
    }
}

/// A request to approve a lease. It holds no part of the definition it is
/// bound to, which may name a secret's source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LeaseRequest {
    pub kind: LeaseKind,
    /// Its lease's name as a path spells it, such as `devices/tests`.
    pub name: String,
    pub request: Selector,
    pub status: DecisionStatus,
    pub reason: String,
}

/// What the spaces of a machine that the caller reads hold, and the
/// simulators no space leases.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct MachineLeases {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<LeaseKind>,
    #[serde(default)]
    pub spaces: Vec<SpaceLeases>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unleased_simulators: Vec<Simulator>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpaceLeases {
    pub space: Selector,
    pub id: SpaceId,
    pub name: SpaceName,
    pub leases: Leases,
}

/// One lease, or one request for a lease, of any kind.
#[derive(Debug, Clone, Copy)]
pub enum Lease<'a> {
    Port(&'a PortReservation),
    Simulator(&'a Simulator),
    Containers(&'a LeasedContainers),
    Resource(&'a ResourceLease),
    Request(&'a LeaseRequest),
}

impl Leases {
    /// Every lease in the order of their kinds, then the requests.
    pub fn each(&self) -> impl Iterator<Item = Lease<'_>> {
        (self.ports.iter().map(Lease::Port))
            .chain(self.simulators.iter().map(Lease::Simulator))
            .chain(self.containers.iter().map(Lease::Containers))
            .chain(self.resources.iter().map(Lease::Resource))
            .chain(self.requests.iter().map(Lease::Request))
    }

    /// How many leases it holds, without the requests.
    pub fn held(&self) -> usize {
        let request = |lease: &Lease<'_>| matches!(lease, Lease::Request(_));
        self.each().filter(|lease| !request(lease)).count()
    }

    pub fn pending(&self) -> usize {
        let pending = |request: &&LeaseRequest| request.status == DecisionStatus::Pending;
        self.requests.iter().filter(pending).count()
    }

    /// It with the leases and requests of `kind` alone.
    #[must_use]
    pub fn of_kind(self, kind: LeaseKind) -> Self {
        Self {
            only: Some(kind),
            ..self.retaining(|lease| lease.kind() == kind)
        }
    }

    /// It with only what `name` names: one lease or each lease of a pool.
    #[must_use]
    pub fn named(self, name: &str) -> Self {
        self.retaining(|lease| lease.is_named(name))
    }

    /// The `field` of its first lease that records one.
    pub fn value(&self, field: LeaseField) -> Option<Value> {
        self.each().find_map(|lease| lease.value(field))
    }

    /// The names of what it holds as a path spells them, each once.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in self.each().filter_map(Lease::name) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    fn retaining(mut self, keep: impl Fn(Lease<'_>) -> bool) -> Self {
        self.ports.retain(|port| keep(Lease::Port(port)));
        self.simulators.retain(|sim| keep(Lease::Simulator(sim)));
        self.containers = (self.containers).filter(|project| keep(Lease::Containers(project)));
        self.resources.retain(|lease| keep(Lease::Resource(lease)));
        self.requests.retain(|asked| keep(Lease::Request(asked)));
        self
    }

    /// Adds each of `requests` that asks for a lease not held.
    #[must_use]
    pub fn with_requests<'a>(
        mut self,
        requests: impl IntoIterator<Item = &'a ApprovalRequest>,
    ) -> Self {
        let held: Vec<(LeaseKind, Option<String>)> = (self.each())
            .map(|lease| (lease.kind(), lease.name()))
            .collect();
        let unheld = (requests.into_iter())
            .filter_map(LeaseRequest::of)
            .filter(|asked| !held.contains(&(asked.kind, Some(asked.name.clone()))));
        self.requests.extend(unheld);
        self
    }
}

impl MachineLeases {
    /// The names of what its spaces hold, each once.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = (self.spaces.iter())
            .flat_map(|space| space.leases.names())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// It with only what `name` names in any of its spaces, without the
    /// spaces that hold nothing of that name.
    #[must_use]
    pub fn named(self, name: &str) -> Self {
        let named = |space: SpaceLeases| SpaceLeases {
            leases: space.leases.named(name),
            ..space
        };
        Self {
            only: self.only,
            spaces: (self.spaces.into_iter().map(named))
                .filter(|space| space.leases.each().next().is_some())
                .collect(),
            unleased_simulators: Vec::new(),
        }
    }
}

impl LeaseRequest {
    /// The lease an active `request` asks for; none for one that asks for
    /// something else, such as a merge.
    pub fn of(request: &ApprovalRequest) -> Option<Self> {
        if !request.active {
            return None;
        }
        let name = request.name.clone();
        let (kind, name) = match (&request.target, &request.specification) {
            (Target::Port(_), _) => (LeaseKind::Ports, name),
            (Target::Simulator, _) => (LeaseKind::Sims, name),
            (Target::Secret(_), _) => (LeaseKind::Secrets, name),
            (Target::Resource { pool, .. }, Specification::Resource(bound))
                if bound.repository.is_some() =>
            {
                (LeaseKind::Repos, pooled(pool, &name))
            }
            (Target::Resource { pool, .. }, _) => (LeaseKind::Resources, pooled(pool, &name)),
            (
                Target::Merge
                | Target::Unmerge
                | Target::IssueOpen
                | Target::PrOpen
                | Target::Push
                | Target::LabelChange
                | Target::Action(_),
                _,
            ) => return None,
        };
        Some(Self {
            kind,
            name,
            request: request.number.approval(),
            status: request.status,
            reason: request.reason.clone(),
        })
    }
}

fn pooled(pool: &str, name: &str) -> String {
    format!("{pool}/{name}")
}

impl Lease<'_> {
    pub fn kind(self) -> LeaseKind {
        match self {
            Self::Port(_) => LeaseKind::Ports,
            Self::Simulator(_) => LeaseKind::Sims,
            Self::Containers(_) => LeaseKind::Containers,
            Self::Resource(lease) if lease.repository.is_some() => LeaseKind::Repos,
            Self::Resource(_) => LeaseKind::Resources,
            Self::Request(asked) => asked.kind,
        }
    }

    /// What names it after its kind in a path; none for one its kind names
    /// alone.
    pub fn name(self) -> Option<String> {
        match self {
            Self::Port(port) => Some(port.name.clone()),
            Self::Simulator(sim) => sim.lease_name.clone(),
            Self::Containers(_) => None,
            Self::Resource(lease) => Some(pooled(&lease.pool, &lease.name)),
            Self::Request(asked) => Some(asked.name.clone()),
        }
    }

    /// Its path after its space, such as `resources/devices/tests`.
    pub fn path(self) -> String {
        match self.name() {
            Some(name) => format!("{}/{name}", self.kind()),
            None => self.kind().to_string(),
        }
    }

    pub fn is_named(self, wanted: &str) -> bool {
        let Some(name) = self.name() else {
            return false;
        };
        let pool = match self.kind().naming() {
            LeaseNaming::PoolAndName => name.split_once('/').map(|(pool, _)| pool),
            LeaseNaming::Alone | LeaseNaming::Name => None,
        };
        name == wanted || pool == Some(wanted)
    }

    /// Its `field`; none where it records none, as a request has no port's
    /// number.
    pub fn value(self, field: LeaseField) -> Option<Value> {
        let text = match (self, field) {
            (Self::Port(port), LeaseField::Number) => {
                return Some(Value::Number(port.port.into()));
            }
            (Self::Port(port), LeaseField::Env) => Some(port.env_var.clone()),
            (Self::Port(port), LeaseField::Reason) => port.reason.clone(),
            (Self::Simulator(sim), LeaseField::Device) => Some(sim.device.clone()),
            (Self::Simulator(sim), LeaseField::Runtime) => Some(sim.runtime.clone()),
            (Self::Simulator(sim), LeaseField::Udid) => sim.udid.clone(),
            (Self::Simulator(sim), LeaseField::State) => Some(sim.state.to_string()),
            (Self::Simulator(sim), LeaseField::Reason) => sim.reason.clone(),
            (Self::Resource(lease), LeaseField::Member) => Some(lease.resource.clone()),
            (Self::Resource(lease), LeaseField::Mode) => Some(lease.mode.to_string()),
            (Self::Resource(lease), LeaseField::Path) => {
                (lease.repository.as_ref()).map(|repository| repository.path.display().to_string())
            }
            (Self::Resource(lease), LeaseField::Reason) => lease.reason.clone(),
            (Self::Request(asked), LeaseField::State) => Some(asked.status.to_string()),
            (Self::Request(asked), LeaseField::Reason) => Some(asked.reason.clone()),
            _ => None,
        };
        text.map(Value::Text)
    }
}

impl From<Containers> for LeasedContainers {
    fn from(described: Containers) -> Self {
        Self {
            project: described.project,
            services: Some(described.services),
            services_error: described.services_error,
        }
    }
}

impl From<ContainerProject> for LeasedContainers {
    fn from(project: ContainerProject) -> Self {
        Self {
            project,
            services: None,
            services_error: None,
        }
    }
}

#[cfg(test)]
mod tests;
