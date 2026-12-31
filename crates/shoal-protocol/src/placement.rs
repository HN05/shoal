use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_states::states;

pub mod snapshot;
pub mod speeds;

use snapshot::Lifetime;

states! {
    #[derive(Default)]
    Policy {
        Local => "local",
        #[default]
        Balanced => "balanced",
        External => "external",
    }
}

/// The machines go in order of preference, the first first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placement {
    pub ranked: Vec<Placed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
}

impl Placement {
    pub fn chosen(&self) -> Option<&Placed> {
        self.ranked.first()
    }

    /// Where `machine` ranks, 0 first, after every ranked machine where it
    /// ranks nowhere.
    pub fn rank_of(&self, machine: &MemberId) -> usize {
        (self.ranked.iter())
            .position(|placed| &placed.machine == machine)
            .unwrap_or(self.ranked.len())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    pub machine: MemberId,
    #[serde(flatten)]
    pub reason: Reason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Reason {
    Local,
    Intermittent,
    CallerHasRoom,
    /// The home of a worktree the start reads or writes.
    WorktreeHome,
    /// A machine with a replica of a worktree the start reads or writes.
    WorktreeReplica,
    Faster {
        speed: speeds::Speed,
    },
    Slower {
        speed: speeds::Speed,
    },
    /// A machine whose admission lets the heavy start in now,
    /// with `memory_free` bytes spare, none while it reads none.
    HeavySlot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory_free: Option<u64>,
    },
    NoHeavyAgents,
    /// A machine where no heavy work waits, with
    /// `memory_free` bytes spare, none while it reads none.
    NoHeavyWaiting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory_free: Option<u64>,
    },
    HeavyWaiting {
        waiting: u32,
    },
    Caller {
        lifetime: Lifetime,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Skipped {
    pub machine: MemberId,
    pub why: SkippedBy,
}

states! {
    SkippedBy {
        NoRepository => "no_repository",
        NoMode => "no_mode",
        NoAgent => "no_agent",
        Undescribed => "undescribed",
        Away => "away",
        Paused => "paused",
        NoHeavyAgents => "no_heavy_agents",
    }
}
