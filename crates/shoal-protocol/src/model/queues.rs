use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::QueueEntry;
use crate::hub::{Machine, directory::RepositoryOrigin};
use crate::queue::holds::size_label;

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

impl DiskStatus {
    fn diagnosis(&self) -> &'static str {
        match self.problem {
            DiskProblem::LowSpace => "Low disk space",
            DiskProblem::ReadingUnavailable => "Disk reading unavailable",
            DiskProblem::StoreWriteFailed => "Store write failed",
            DiskProblem::ReserveUnavailable => "Store reserve unavailable",
        }
    }

    fn shortfall(&self) -> Option<String> {
        let free = self.free_bytes?;
        if !self.cleanup_exhausted || free >= self.reopen_bytes {
            return None;
        }
        let bytes = self.reopen_bytes - free;
        let amount = match bytes {
            0..1024 => size_label(bytes),
            1024..1_048_576 => format!("{} KiB", bytes.div_ceil(1 << 10)),
            1_048_576..1_073_741_824 => format!("{} MiB", bytes.div_ceil(1 << 20)),
            _ => {
                let tenths = (u128::from(bytes) * 10).div_ceil(1 << 30);
                format!("{}.{} GiB", tenths / 10, tenths % 10)
            }
        };
        Some(amount)
    }

    pub fn summary(&self) -> String {
        let message = match (self.problem, self.shortfall()) {
            (DiskProblem::LowSpace, Some(amount)) => format!("Free {amount}"),
            _ => self.diagnosis().to_owned(),
        };
        format!("{message} on {}  {}", self.machine, self.path)
    }
}

impl std::fmt::Display for DiskStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "{} on {}", self.diagnosis(), self.machine)?;
        writeln!(f, "  {}", self.path)?;
        let threshold = size_label(self.reopen_bytes);
        if let Some(free) = self.free_bytes {
            write!(f, "  {} free  ·  {threshold} required", size_label(free))?;
        } else {
            write!(f, "  Recovery requires {threshold} free")?;
        }
        if let Some(amount) = self.shortfall() {
            write!(f, "\n  Cleanup fell short. Free {amount} more.")?;
        }
        Ok(())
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
    /// The commands, seed builds and CI jobs this machine runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub running: Vec<RunningBuild>,
    /// What holds each listed machine's memory.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loads: Vec<super::MachineLoad>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreachable: Vec<UnreachableQueue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_unreachable: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pooled: Vec<PooledEntry>,
}

/// When a running build is predicted to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PredictedEnd {
    By {
        at: crate::time::UnixTime,
    },
    /// It waits to resume as waiting work, so no booking waits for its end.
    Paused,
}

impl PredictedEnd {
    /// The end `left` from `now`, none without one.
    pub fn after(left: Option<std::time::Duration>, now: crate::time::UnixTime) -> Option<Self> {
        left.map(|left| Self::By { at: now + left })
    }
}

/// A command, seed build or CI job running on this machine, named after the
/// space it runs in, with what admission reserves for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunningBuild {
    pub kind: crate::state::QueueKind,
    pub repository_id: shoal_ids::repository_ids::RepositoryId,
    pub space_id: shoal_ids::space_ids::SpaceId,
    pub name: crate::space_names::SpaceName,
    /// A command's key, or a CI job's name.
    pub runs: Option<String>,
    pub reservation: super::Reservation,
    /// When it is predicted to end, as admission books the memory its end
    /// frees; none while how long it takes is unknown and once it ran past
    /// that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<PredictedEnd>,
    /// The other machine that runs it, whose repository ID is that
    /// machine's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    /// For another machine's build, its repository as every machine tells
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<RepositoryOrigin>,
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

/// What a selector names among the waiting work of every joined machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueueTarget {
    Entry(Box<MachineEntry>),
    Pooled(PooledEntry),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueuePart {
    Disk(DiskStatus),
    Entry(Box<MachineEntry>),
    Unreachable(UnreachableQueue),
    HubUnreachable(String),
    Pooled(PooledEntry),
    Running(RunningBuild),
    Load(super::MachineLoad),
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
                QueuePart::Running(build) => queues.running.push(build),
                QueuePart::Load(load) => queues.loads.push(load),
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
        let running = self.running.into_iter().map(QueuePart::Running);
        let loads = self.loads.into_iter().map(QueuePart::Load);
        entries
            .chain(self.disk.into_iter().map(QueuePart::Disk))
            .chain(unreachable)
            .chain(hub)
            .chain(pooled)
            .chain(running)
            .chain(loads)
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

impl RunningBuild {
    pub fn elsewhere(&self) -> bool {
        self.machine.is_some()
    }
}

impl MachineEntry {
    pub fn elsewhere(&self) -> Option<&Machine> {
        self.machine.as_ref().filter(|_| !self.here)
    }
}

#[cfg(test)]
mod tests;
