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
}

/// A piece of [`Queues`], which a response carries in pages.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueuePart {
    Entry(Box<MachineEntry>),
    Unreachable(UnreachableQueue),
    HubUnreachable(String),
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
        entries.chain(unreachable).chain(hub).collect()
    }

    /// This machine's entries.
    pub fn here(&self) -> impl Iterator<Item = &QueueEntry> {
        (self.entries.iter())
            .filter(|listed| listed.here)
            .map(|listed| &listed.entry)
    }

    /// The listed entry whose ID is `id`.
    pub fn find(&self, id: &str) -> Option<&MachineEntry> {
        self.entries.iter().find(|listed| listed.entry.id == id)
    }
}

impl MachineEntry {
    /// The machine other than the one that lists it whose queue it waits
    /// in, which a request to start or cancel it names.
    pub fn elsewhere(&self) -> Option<&Machine> {
        self.machine.as_ref().filter(|_| !self.here)
    }
}
