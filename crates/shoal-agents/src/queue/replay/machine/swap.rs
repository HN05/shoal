use crate::capacity;
use crate::queue::replay::Swap;

use super::{Machine, Work};

impl Machine {
    /// The bytes swap on disk holds: what paused commands held, and what
    /// the running work and growth outside it hold past RAM.
    fn swapped(&self, swap: Swap) -> u64 {
        let paused = (self.work.iter())
            .filter(|work| work.paused())
            .map(Work::holds)
            .fold(0, u64::saturating_add);
        paused.saturating_add(self.past_ram(swap))
    }

    /// The bytes the running work and growth outside it hold past RAM.
    pub(super) fn past_ram(&self, swap: Swap) -> u64 {
        self.in_use().saturating_sub(swap.ram)
    }

    /// The share of their recorded pace the runs keep while what the
    /// running work and growth outside it hold passes RAM: RAM's share of
    /// what they hold, as though the runs read every page alike, so each
    /// waits on swap for the rest.
    pub(super) fn resident_share(&self) -> f64 {
        let (Some(swap), in_use) = (self.memory.swap, self.in_use()) else {
            return 1.0;
        };
        match in_use > swap.ram {
            true => swap.ram as f64 / in_use as f64,
            false => 1.0,
        }
    }

    /// The free swap on disk, none where the replay leaves swap out.
    pub(super) fn free_swap(&self) -> Option<u64> {
        let swap = self.memory.swap?;
        Some(swap.disk.saturating_sub(self.swapped(swap)))
    }

    /// Whether swap on disk is full, past which the kernel's OOM killer
    /// acts.
    pub(super) fn swap_full(&self) -> bool {
        let Some(swap) = self.memory.swap else {
            return false;
        };
        self.swapped(swap) > swap.disk
    }

    /// The bytes of the reserve for the running work's mispredictions, its
    /// margins pooled, that free swap on disk holds, as the daemon's
    /// default `load` lets it.
    pub(super) fn covered_reserve(&self) -> u64 {
        let pool = capacity::Agents::count(self.activities()).margin_reserve;
        pool.min(self.free_swap().unwrap_or(0))
    }
}
