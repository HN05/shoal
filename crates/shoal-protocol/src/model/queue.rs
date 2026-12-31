use crate::rank::QueueRank;
use crate::space_names::{SpaceName, SpaceSelector};
use crate::state::{QueueKind, QueueState};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use crate::progress::Blocker;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueueEntry {
    pub id: shoal_ids::queue_entry_ids::QueueEntryId,
    pub kind: QueueKind,
    pub repository_id: Option<RepositoryId>,
    pub name: SpaceName,
    pub agent: crate::agent::Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    #[serde(
        default,
        skip_serializing_if = "crate::config::permissions::PermissionsConfig::is_empty"
    )]
    pub narrowing: crate::config::permissions::PermissionsConfig,
    pub issue_title: Option<String>,
    pub state: QueueState,
    /// 1-based; `None` once starting.
    pub position: Option<usize>,
    pub created_at: crate::time::UnixTime,
    /// The space a launch starts its agent in, or a restore's own; none for
    /// a launch whose caller records the space once admitted, and a CI job's.
    pub space_id: Option<SpaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_by: Option<SpaceId>,
    /// What still blocks a waiting launch: workspace and queued launch
    /// names, issue URLs, `its setup` and `the hub's pool`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<String>,
    /// Why the setup a waiting launch waits for does not run, with what starts
    /// it, for which `shoal queue start` refuses the launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_hold: Option<String>,
    /// What a waiting entry waits for; none once it starts or fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<EntryWait>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Box<QueuedJob>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<crate::runs::Estimate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<QueueRank>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What a running command, seed build or CI job holds, and what admission
/// reserves for it beyond that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reservation {
    pub holds: crate::byte_counts::ByteCount,
    pub reserves: crate::byte_counts::ByteCount,
    /// How many earlier runs of its key its prediction read; none where it
    /// reserves by its estimate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted_from: Option<u32>,
}

/// Why a waiting entry has not started, as the last admission pass and its
/// blockers say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EntryWait {
    /// Nothing held it at the last pass: only the next pass or the stagger
    /// stands before its start.
    Next,
    /// `machine` is the hold of its machine, such as memory past a level,
    /// where that holds it.
    Held {
        held_by: HeldBy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<HoldCause>,
    },
    /// The restore of an agent that stopped idle, which starts only once an
    /// update arrives for it.
    WaitsForUpdate,
    /// A space, an issue or its setup, which the entry's `blockers` name.
    Blocked,
}

/// What held every build's start on a machine at its last admission pass, and
/// for disk, a missing reading or critical memory, every agent's too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "cause", rename_all = "snake_case")]
pub enum HoldCause {
    /// Memory reads past a level, or not yet back below the levels
    /// admission `opens` below: `used_percent` of the machine's memory, or
    /// of Shoal's work's under its limit, in use, and where the kernel
    /// reports stall, some task stalled on memory `stall_percent` of the
    /// last minute and every task `full_stall_percent` of the last ten
    /// seconds. Work stops at the `stop` levels.
    Memory {
        used_percent: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stall_percent: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        full_stall_percent: Option<u8>,
        opens: OpenLevels,
        stop: MemoryLevel,
    },
    /// macOS reports memory `pressure` past normal, which alone decides
    /// there; admission opens once it reads normal.
    NativeMemory { pressure: NativePressure },
    /// The filesystem that holds `path`, the one with the least space, has
    /// `free` bytes, below the `opens` bytes at which admission opens again.
    Disk {
        path: std::path::PathBuf,
        free: u64,
        opens: u64,
    },
    /// Admission could not read `reading`.
    Reading { reading: MissingReading },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryLevel {
    pub used_percent: u8,
    pub stall_percent: u8,
}

/// A memory pressure level past normal that macOS reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NativePressure {
    Warning,
    Critical,
}

/// The levels memory must read below for admission to open: memory in
/// use, some task's stall over the last minute and every task's over the
/// last ten seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OpenLevels {
    pub used_percent: u8,
    pub stall_percent: u8,
    pub full_stall_percent: u8,
}

/// An exclusive cache that waiting work cannot take yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BusyCache {
    pub cache: String,
    pub holder: CacheHolder,
}

/// What keeps an exclusive cache from waiting work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CacheHolder {
    /// Work of a space, without a number once the space is gone.
    Space {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<SpaceNumber>,
    },
    /// The warming of `cache`.
    Warming { cache: String },
    /// Waiting work ranked above it, which takes the cache first.
    WorkAhead,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum HeldBy {
    /// What memory below the warning threshold leaves the entry, once the
    /// work that outranks it has taken its share, is `left` bytes, no more
    /// than the `needed` bytes the entry is expected to use. `whole_machine`
    /// says `needed` is all the machine's work may use, at which admission
    /// counts a build whose estimate passes it.
    Memory {
        needed: u64,
        left: u64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole_machine: bool,
    },
    /// The highest-ranked build that waits for memory, booked to start by
    /// `at`, or once a running build of unknown length ends where `at` is
    /// none. `needed` and `whole_machine` are as for `Memory`.
    Booked {
        needed: u64,
        left: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<crate::time::UnixTime>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole_machine: bool,
    },
    /// A build that neither ends before the booking of one ranked above it
    /// nor fits beside it: it would end by `ends`, none while how long it
    /// takes is unknown, and `booked` is none while that booking is.
    BehindBooking {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        booked: Option<crate::time::UnixTime>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ends: Option<crate::time::UnixTime>,
    },
    Unestimated,
    BehindUnestimated,
    Disk,
    DiskRecovery,
    ItemsClaimed,
    NoWaitingWrapper,
    MaxHeavyAgents,
    MaxJobs,
    RepositoryLimit,
    Permits,
    /// Admission could not read `reading`.
    Reading {
        reading: MissingReading,
    },
    /// Memory is past its stop level, or every task stalls on memory past
    /// its stop level before that stall has held long enough to stop work.
    Pressure,
    /// The machine's CPU, niced time included, was `busy` percent busy, at
    /// or above the `level` percent a job beside running ones waits at.
    Cpu {
        busy: u8,
        level: u8,
    },
    Moving,
    Hub,
    /// A restore whose agent's place a terminal restores, which waits a
    /// short while for that place to carry it out.
    RestoringPlace,
    /// Work that needs the named caches, which waits until the warming of
    /// each that brings its build inputs ends, at most until `until` where
    /// its patience is limited.
    Warming {
        caches: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<crate::time::UnixTime>,
    },
    /// Work that needs exclusive caches others hold, or that work ranked
    /// above it takes first.
    CachesBusy {
        caches: Vec<BusyCache>,
    },
    /// A restore of an agent, or a run, that load or disk space stopped,
    /// which waits for the recovery interval's healthy readings.
    Recovery,
    /// A restore of an agent the OOM killer ended `kills` times in a row,
    /// which waits until `until` before it starts again.
    OomBackoff {
        kills: u32,
        until: crate::time::UnixTime,
    },
    /// The proxy of a running agent found the upstream the entry would
    /// send its requests to under `limit`, which stands until `until`: for
    /// `model`, at `upstream` when its proxy sends its own key. The daemon
    /// sends a refused request again at `next_probe`, when it will.
    UpstreamLimit {
        limit: crate::executions::ServiceLimit,
        until: crate::time::UnixTime,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        upstream: Option<String>,
        /// The other machine of the hub that reported the limit; none for
        /// one this machine met.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reported_by: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next_probe: Option<crate::time::UnixTime>,
    },
}

/// The runner label of the CI jobs that run in a Shoal workspace.
pub const WORKSPACE_LABEL: &str = "shoal";
/// The runner label of the CI jobs that run in containers, whatever else
/// they carry.
pub const CONTAINER_LABEL: &str = "docker";

/// Whether a CI job that runs on `labels` asks for a Shoal workspace with
/// its steps in containers.
pub fn in_workspace_containers(labels: &[String]) -> bool {
    let carries = |wanted: &str| labels.iter().any(|label| label == wanted);
    carries(WORKSPACE_LABEL) && carries(CONTAINER_LABEL)
}

/// The labels a runner takes CI jobs on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunnerLabels {
    /// The labels it asks the forge for.
    pub names: Vec<String>,
    /// Whether it runs the jobs that [`in_workspace_containers`] picks out.
    pub workspace_containers: bool,
}

impl RunnerLabels {
    /// Whether the runner takes a job that runs on `labels`: the forge
    /// gives it a job whose labels it has, all of them, and Shoal holds
    /// back one in a workspace's containers from a runner that runs none.
    pub fn take(&self, labels: &[String]) -> bool {
        labels.iter().all(|label| self.names.contains(label))
            && (self.workspace_containers || !in_workspace_containers(labels))
    }
}

/// A reading admission needs and could not take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MissingReading {
    /// The machine's memory.
    Memory,
    /// The memory of the machine's work under its limit.
    WorkMemory,
    /// The machine's busy CPU over the CPU warning's window, which a job
    /// beside running ones waits for.
    Cpu,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedJob {
    pub job: crate::forge::ci::runner::WaitingJob,
    pub run: crate::forge::ci::runner::JobRun,
    /// The spaces its run is for: those that link the run's PR, workspaces
    /// first, or the workspace that owns the branch it ran on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub space_ids: Vec<SpaceId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default_branch: bool,
    /// The bytes a run of the job needs at least, as protection stopping
    /// its earlier attempt on a machine of the hub showed. Every machine's
    /// estimate of it starts from this lower bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower_bound: Option<u64>,
}

impl QueueEntry {
    pub fn job_repository(&self) -> anyhow::Result<&RepositoryId> {
        use anyhow::Context as _;
        (self.repository_id.as_ref()).context("the job's entry names no repository")
    }

    pub fn space(&self) -> Option<&SpaceId> {
        self.space_id.as_ref()
    }

    /// What held the waiting entry back at the last admission pass.
    pub fn held_by(&self) -> Option<&HeldBy> {
        match &self.wait {
            Some(EntryWait::Held { held_by, .. }) => Some(held_by),
            _ => None,
        }
    }

    pub fn waits_for_update(&self) -> bool {
        self.wait == Some(EntryWait::WaitsForUpdate)
    }

    /// Whether queue listings show the entry: all but the restore of an
    /// asleep agent, which takes no slot and holds back no work.
    pub fn listed(&self) -> bool {
        !self.waits_for_update()
    }

    /// Whether the entry has a place among the waiting entries, which
    /// numbers it and counts it in the waiting total.
    pub fn holds_a_place(&self) -> bool {
        self.state == QueueState::Queued && self.listed()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct StoppedSpace {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<QueueEntry>,
    pub other_processes: usize,
    pub saved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_run: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueueRequest {
    pub name: SpaceName,
    pub start: QueuedStart,
    pub env: std::collections::BTreeMap<String, String>,
    /// The daemon starts the entry itself, outside the caller's processes,
    /// whether or not a limit applies, unless the launch runs `here`.
    pub space: SpaceSelector,
    /// What blocks the launch; it always queues while any remains.
    #[serde(default)]
    pub blockers: Vec<Blocker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedStart {
    pub launch: crate::protocol::operations::QueuedLaunch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<crate::forge::items::reference::ItemInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueueAdmission {
    pub start: bool,
    /// The launch's entry; `None` once an agent took it over.
    pub entry: Option<QueueEntry>,
    /// Entries waiting, including this one when it waits.
    pub waiting: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueuedPlan {
    pub entry: QueueEntry,
    pub start: QueuedStart,
}

#[cfg(test)]
mod tests;
