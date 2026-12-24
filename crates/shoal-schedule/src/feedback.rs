//! Starts builds by what the machine is doing. One order, the queue's rank
//! down to first arrival, decides which build starts, gives way and resumes.
//! Only the replay runs it; the daemon admits builds by their estimates.

use std::collections::HashMap;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::rank::Band;

pub mod cpu;
mod giving_way;
pub mod growth;
pub mod response;
pub mod stall;
mod starting;

use growth::pooled;

/// `Machine::pause_frees` where a pause frees all of a build's memory.
pub const ALL_FREED: u32 = 1000;

/// The thousandths of a core one job keeps busy.
const ONE_CORE: u64 = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Machine {
    /// The memory all work and everything else on the machine holds.
    pub in_use: u64,
    /// What `in_use` falls by once the actions under way take effect.
    pub freeing: u64,
    /// The memory in use past which nothing starts.
    pub start_below: u64,
    /// The memory in use past which builds give way.
    pub limit: u64,
    /// What the other work that Shoal may stop holds.
    pub others: u64,
    pub free_swap: u64,
    /// What the machine moves to swap before Shoal can respond again.
    pub swaps_in_time: u64,
    /// The thousandths of a build's memory that leave RAM once it is paused.
    pub pause_frees: u32,
    /// The thousandths of a core busy since the last start showed.
    pub busy: u64,
    /// The thousandths of a core the user lets work keep busy.
    pub may_keep_busy: u64,
    /// Whether an action has yet to show in the readings.
    pub settling: bool,
    /// Whether the machine has measured how fast it responds.
    pub response_known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    pub id: QueueEntryId,
    pub band: Band,
    pub stand: Stand,
    pub before: Before,
    /// What it may grow by before Shoal can respond, none while no run has
    /// shown it.
    pub growth: Option<u64>,
    /// The thousandths of a core it uses from its start, while it waits or
    /// started too recently for the readings to show them.
    pub to_show: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stand {
    Waiting,
    Running {
        holds: u64,
        tokens: Tokens,
        /// Whether it has used no CPU for longer than its earlier runs did.
        stalled: bool,
    },
    Frozen {
        resident: u64,
        swapped: u64,
        /// Whether it is frozen for longer than its run survives: it may
        /// time out, or hold a lock that other work waits for.
        too_long: bool,
    },
    /// A stop of it is under way.
    Stopping,
}

/// How a build's last start ended, and the most it ever held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Before {
    New,
    Stopped {
        held: u64,
    },
    /// The kernel killed it for memory.
    Killed {
        held: u64,
    },
}

impl Before {
    pub fn held(self) -> Option<u64> {
        match self {
            Self::New => None,
            Self::Stopped { held } | Self::Killed { held } => Some(held),
        }
    }
}

/// The jobserver tokens of a running build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tokens {
    /// It follows no jobserver, or runs one job.
    None,
    Granted {
        jobs: u32,
    },
    /// Shoal took back all but one job's.
    Withheld {
        jobs: u32,
        /// What it held before, which its jobs take again.
        held: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Start(QueueEntryId),
    WithholdTokens(QueueEntryId),
    ReturnTokens(QueueEntryId),
    Freeze(QueueEntryId),
    /// Move this many bytes of a frozen build to swap.
    Swap(QueueEntryId, u64),
    Thaw(QueueEntryId),
    Stop(QueueEntryId),
    /// It holds more than the machine has with nothing beside it.
    FailTooLarge(QueueEntryId),
    /// Only work other than builds can free what is missing.
    FreeOutside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Memory {
        needs: u64,
        left: u64,
    },
    Cpu,
    /// The last action has yet to show, or the use of a build that no run
    /// foretells.
    Settling,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub actions: Vec<Action>,
    pub held: HashMap<QueueEntryId, Hold>,
}

impl Build {
    /// Whether it holds memory that only its own end or a stop frees.
    fn present(&self) -> bool {
        matches!(self.stand, Stand::Running { .. } | Stand::Frozen { .. })
    }

    fn frozen(&self) -> bool {
        matches!(self.stand, Stand::Frozen { .. })
    }

    fn running(&self) -> bool {
        matches!(self.stand, Stand::Running { .. })
    }

    fn waiting(&self) -> bool {
        matches!(self.stand, Stand::Waiting)
    }

    fn stalled(&self) -> bool {
        matches!(self.stand, Stand::Running { stalled: true, .. })
    }

    /// The bytes in RAM that its stop frees.
    fn resident(&self) -> u64 {
        match self.stand {
            Stand::Running { holds, .. } => holds,
            Stand::Frozen { resident, .. } => resident,
            Stand::Waiting | Stand::Stopping => 0,
        }
    }

    /// The bytes in swap that its stop frees.
    fn swapped(&self) -> u64 {
        match self.stand {
            Stand::Frozen { swapped, .. } => swapped,
            _ => 0,
        }
    }

    /// The bytes that still leave RAM once it is paused, where a pause frees
    /// these `thousandths` of its memory.
    fn moves_to_swap(&self, thousandths: u32) -> u64 {
        let swapped = self.swapped();
        let holds = u128::from(self.resident()) + u128::from(swapped);
        let leaves = holds * u128::from(thousandths) / u128::from(ALL_FREED);
        u64::try_from(leaves)
            .unwrap_or(u64::MAX)
            .saturating_sub(swapped)
    }

    /// Whether it waits or started too recently for the readings to show it.
    fn fresh(&self) -> bool {
        self.waiting() || self.to_show.is_some()
    }

    /// The memory to keep free for it in full, whatever the others do: what
    /// it is owed, and what a fresh one grows by, as every build does from
    /// its start.
    fn takes(&self) -> u64 {
        match self.fresh() {
            true => self.owed().max(self.growth.unwrap_or(0)),
            false => self.owed(),
        }
    }

    /// What it held before it last ended and holds no longer. It takes that
    /// again, so no other build may use the room meanwhile.
    fn owed(&self) -> u64 {
        let holds = match self.stand {
            Stand::Stopping => return 0,
            Stand::Waiting => 0,
            Stand::Running { holds, .. } => holds,
            Stand::Frozen {
                resident, swapped, ..
            } => resident.saturating_add(swapped),
        };
        self.before.held().unwrap_or(0).saturating_sub(holds)
    }

    fn jobs_to_withhold(&self) -> bool {
        matches!(
            self.stand,
            Stand::Running {
                tokens: Tokens::Granted { .. },
                ..
            }
        )
    }

    /// What it may grow by. Its remaining job grows by its share once the
    /// tokens of the others are withheld.
    fn grows(&self) -> u64 {
        let growth = self.growth.unwrap_or(0);
        match self.stand {
            Stand::Running {
                tokens: Tokens::Withheld { jobs, .. },
                ..
            } => growth.div_ceil(u64::from(jobs.max(1))),
            _ => growth,
        }
    }
}

impl Machine {
    fn settles_at(&self) -> u64 {
        self.in_use.saturating_sub(self.freeing)
    }
}

/// What the running builds need beyond what they hold before Shoal can
/// respond.
fn reserve(builds: &[Build]) -> u64 {
    let running = builds.iter().filter(|build| build.running());
    needs(running.map(|build| (build.takes(), build.grows())))
}

/// What builds need together that each take a sum in full and grow by another.
fn needs(of: impl IntoIterator<Item = (u64, u64)>) -> u64 {
    let mut in_full: u64 = 0;
    let beyond = (of.into_iter()).map(|(takes, growth)| {
        in_full = in_full.saturating_add(takes);
        growth.saturating_sub(takes)
    });
    let beyond = pooled(beyond);
    in_full.saturating_add(beyond)
}

/// What to do about `builds`, the first in the order first.
pub fn decide(machine: &Machine, builds: &[Build]) -> Decision {
    let frozen_too_long = giving_way::frozen_too_long(builds);
    if !frozen_too_long.is_empty() {
        return starting::held_by_settling(builds, frozen_too_long);
    }
    let over = machine.settles_at().saturating_sub(machine.limit);
    if over > 0 {
        return giving_way::past_the_limit(machine, builds, over);
    }
    let growing = giving_way::before_the_limit(machine, builds);
    if !growing.is_empty() {
        return starting::held_by_settling(builds, growing);
    }
    let unblocking = giving_way::for_a_stalled_first(machine, builds);
    if !unblocking.is_empty() {
        return starting::held_by_settling(builds, unblocking);
    }
    starting::next(machine, builds)
}

#[cfg(test)]
mod tests;
