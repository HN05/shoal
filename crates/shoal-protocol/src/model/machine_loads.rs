use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::byte_counts::ByteCount;
use crate::hub::Machine;
use crate::time::UnixTime;

/// What holds a machine's memory as its admission counts it, which `shoal
/// queue` lists for each machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineLoad {
    /// The machine of a hub; none for a machine without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Machine>,
    pub here: bool,
    /// None with memory protection off, and until admission read memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryAccount>,
    /// How busy the machine was over the last day, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used: Vec<UseStep>,
}

/// The machine's use over five minutes from `at`: the share of its CPU
/// that ran any work, niced time included, and the mean and highest share
/// of its RAM in use. Each is none where no reading spans the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UseStep {
    pub at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_busy_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_used_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_peak_percent: Option<u8>,
}

/// How admission counted the machine's memory at its latest reading: the
/// RAM below the warning threshold that nothing uses, and what the running
/// work books of it before new work may start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryAccount {
    pub at: UnixTime,
    pub total: ByteCount,
    /// What the kernel counts as available: free RAM and the caches it can
    /// drop.
    pub available: ByteCount,
    /// The percentage of RAM in use at which memory warns, below which
    /// admission plans.
    pub warning_percent: u8,
    /// The bytes of RAM below that threshold.
    pub below_warning: ByteCount,
    /// The running work's margins that free swap on disk holds, which RAM
    /// then leaves to new work.
    pub swap_covered: ByteCount,
    /// What memory outside Shoal's work reads, none without a reading of
    /// the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<ByteCount>,
    /// What admission keeps free for memory outside Shoal to grow.
    pub outside_margin: ByteCount,
    /// What the memory limit on Shoal's work leaves below its own warning
    /// threshold, where that is less than RAM leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_unused: Option<ByteCount>,
    /// What RAM below the warning threshold leaves once the swap and the
    /// margin above count, or the limit does: what the bookings come out
    /// of.
    pub unused: ByteCount,
    pub bookings: Bookings,
    /// What new work may use: `unused` less the bookings.
    pub left: ByteCount,
    /// By how much the bookings pass `unused`.
    pub short: ByteCount,
}

/// What the running work is expected to use beyond what the memory
/// reading shows it holding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Bookings {
    /// Agents that started too recently for their memory to show, each
    /// counted at `agent_start`.
    pub starting_agents: u32,
    pub agent_start: ByteCount,
    /// What the running CI jobs have yet to use of their central
    /// predictions.
    pub jobs: ByteCount,
    /// What the running commands and seed builds have yet to use of their
    /// central predictions.
    pub builds: ByteCount,
    /// What the running jobs', commands' and seed builds' margins have left,
    /// pooled.
    pub margins: ByteCount,
}

impl Bookings {
    pub fn starting(&self) -> u64 {
        (self.agent_start.0).saturating_mul(u64::from(self.starting_agents))
    }

    pub fn total(&self) -> u64 {
        (self.starting())
            .saturating_add(self.jobs.0)
            .saturating_add(self.builds.0)
            .saturating_add(self.margins.0)
    }
}
