use crate::capacity;
use crate::queue::limits;
use crate::queue::replay::Swap;
use crate::queue::target::Overrun;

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

    /// The bytes swap on disk holds, none where the replay leaves swap out.
    pub(super) fn swap_used(&self) -> u64 {
        self.memory.swap.map_or(0, |swap| self.swapped(swap))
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

    pub(super) fn reserve_swap(&self) -> u64 {
        limits::reserve_swap(&self.settings, self.free_swap().unwrap_or(0))
    }

    pub(super) fn covered_reserve(&self) -> u64 {
        let swap_free = self.free_swap().unwrap_or(0);
        limits::covered_reserve(&self.settings, swap_free, self.margin_pool())
    }

    pub(super) fn planned_overrun(&self) -> Overrun {
        let swap_free = self.free_swap().unwrap_or(0);
        limits::planned_overrun(&self.settings, swap_free, self.margin_pool())
    }

    /// The running work's margins for mispredictions, pooled.
    fn margin_pool(&self) -> u64 {
        capacity::Agents::count(self.activities()).margin_reserve
    }
}
