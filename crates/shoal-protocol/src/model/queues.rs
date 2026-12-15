use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::QueueEntry;
use crate::hub::{Machine, directory::RepositoryOrigin};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiskProblem {
    LowSpace,
    ReadingUnavailable,
    StoreWriteFailed,
    ReserveUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DiskStatus {
    pub machine: String,
    pub path: String,
    pub problem: DiskProblem,
    pub free_bytes: Option<u64>,
    pub reopen_bytes: u64,
    pub cleanup_exhausted: bool,
}

impl std::fmt::Display for DiskStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let problem = match self.problem {
            DiskProblem::LowSpace => "low disk space",
            DiskProblem::ReadingUnavailable => "disk reading unavailable",
            DiskProblem::StoreWriteFailed => "store write failed",
            DiskProblem::ReserveUnavailable => "store reserve unavailable",
        };
        write!(f, "{} at {} on {}", problem, self.path, self.machine)?;
        if let Some(free) = self.free_bytes {
            write!(f, ", {free} bytes free")?;
            if self.cleanup_exhausted && free < self.reopen_bytes {
                write!(
                    f,
                    ". Cleanup could not free enough space. Free at least {} more bytes",
                    self.reopen_bytes - free
                )?;
            }
        }
        write!(f, ". Recovery requires {} free bytes", self.reopen_bytes)
    }
}

/// An entry's position counts only its own machine's waiting entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    pub here: bool,
    /// For another machine's entry, its repository as every machine tells
    /// it, since the entry's repository ID is that machine's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    pub entry: QueueEntry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnreachableQueue {
    pub machine: Machine,
    pub error: String,
}

/// This machine's entries come first, then each other machine's in the hub's
/// order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Queues {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<DiskStatus>,
    pub entries: Vec<MachineEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreachable: Vec<UnreachableQueue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_unreachable: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pooled: Vec<PooledEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PooledEntry {
    pub id: shoal_ids::space_ids::SpaceId,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub name: crate::space_names::SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<crate::model::SpaceTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<crate::progress::RecordedBlocker>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueuePart {
    Disk(DiskStatus),
    Entry(Box<MachineEntry>),
    Unreachable(UnreachableQueue),
    HubUnreachable(String),
    Pooled(PooledEntry),
}

impl Queues {
    pub fn from_parts(parts: Vec<QueuePart>) -> Self {
        let mut queues = Self::default();
        for part in parts {
            match part {
                QueuePart::Disk(disk) => queues.disk = Some(disk),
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
            .chain(self.disk.into_iter().map(QueuePart::Disk))
            .chain(unreachable)
            .chain(hub)
            .chain(pooled)
            .collect()
    }

    pub fn find(&self, id: &str) -> Option<&MachineEntry> {
        self.entries.iter().find(|listed| listed.entry.id == id)
    }

    pub fn find_pooled(&self, named: &str) -> Option<&PooledEntry> {
        let selector = crate::space_names::SpaceSelector::parse(named).ok()?;
        (self.pooled.iter()).find(|space| selector.selects(&space.id, space.number))
    }
}

impl MachineEntry {
    pub fn elsewhere(&self) -> Option<&Machine> {
        self.machine.as_ref().filter(|_| !self.here)
    }
}
