//! The agent queues of every joined machine, as one listing.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::QueueEntry;
use crate::hub::{Machine, directory::RepositoryOrigin};

/// An entry of one machine's queue, whose position counts that machine's
/// waiting entries alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineEntry {
    /// Its machine; none on a machine in no hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    /// Whether it waits on the machine that lists it.
    pub here: bool,
    /// For another machine's entry, its repository as every machine tells
    /// it, since the entry's repository ID is that machine's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    pub entry: QueueEntry,
}

/// A machine whose queue the listing lacks, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnreachableQueue {
    pub machine: Machine,
    pub error: String,
}

/// Every joined machine's queue: this machine's entries first, then each
/// other machine's in the hub's order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Queues {
    pub entries: Vec<MachineEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreachable: Vec<UnreachableQueue>,
    /// Why the hub could not name the other machines, whose queues the
    /// listing then lacks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_unreachable: Option<String>,
    /// The starts and CI jobs that wait in the hub's pool, which no
    /// machine's queue holds until a machine claims one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pooled: Vec<PooledEntry>,
}

/// A start or a CI job that waits in the hub's pool, as the queue lists it:
/// by its space, which no machine records yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PooledEntry {
    pub id: shoal_ids::space_ids::SpaceId,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub name: crate::space_names::SpaceName,
    /// The repository it starts in, by which a repository filter keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    /// The task of a CI job's space; none for a start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<crate::model::SpaceTask>,
}

/// A piece of [`Queues`], which a response carries in pages.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueuePart {
    Entry(Box<MachineEntry>),
    Unreachable(UnreachableQueue),
    HubUnreachable(String),
    Pooled(PooledEntry),
}

impl Queues {
    /// The listing `parts` hold, in the order [`Self::into_parts`] gives.
    pub fn from_parts(parts: Vec<QueuePart>) -> Self {
        let mut queues = Self::default();
        for part in parts {
            match part {
                QueuePart::Entry(entry) => queues.entries.push(*entry),
                QueuePart::Unreachable(machine) => queues.unreachable.push(machine),
                QueuePart::HubUnreachable(error) => queues.hub_unreachable = Some(error),
                QueuePart::Pooled(space) => queues.pooled.push(space),
            }
        }
        queues
    }

    pub fn into_parts(self) -> Vec<QueuePart> {
        let entries = (self.entries.into_iter()).map(|entry| QueuePart::Entry(Box::new(entry)));
        let unreachable = self.unreachable.into_iter().map(QueuePart::Unreachable);
        let hub = self
            .hub_unreachable
            .into_iter()
            .map(QueuePart::HubUnreachable);
        let pooled = self.pooled.into_iter().map(QueuePart::Pooled);
        entries
            .chain(unreachable)
            .chain(hub)
            .chain(pooled)
            .collect()
    }

    /// The listed entry whose ID is `id`.
    pub fn find(&self, id: &str) -> Option<&MachineEntry> {
        self.entries.iter().find(|listed| listed.entry.id == id)
    }

    /// The start that waits in the hub's pool whose space `named` names, by
    /// its ID or number.
    pub fn find_pooled(&self, named: &str) -> Option<&PooledEntry> {
        let selector = crate::space_names::SpaceSelector::parse(named).ok()?;
        (self.pooled.iter()).find(|space| selector.selects(&space.id, space.number))
    }
}

impl MachineEntry {
    /// The machine other than the one that lists it whose queue it waits
    /// in, which a request to start or cancel it names.
    pub fn elsewhere(&self) -> Option<&Machine> {
        self.machine.as_ref().filter(|_| !self.here)
    }
}
