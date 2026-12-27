use crate::capacity;
use crate::queue::limits;
use crate::queue::replay::Swap;
use crate::queue::target::Overrun;

use super::Machine;

impl Machine {
    /// The bytes swap on disk holds: what pauses moved there, and what the
    /// running work and growth outside it hold past RAM.
    fn swapped(&self, swap: Swap) -> u64 {
        let paused = (self.work.iter())
            .map(|work| work.swapped)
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
    /// what of it they keep using, so each waits on swap for the rest.
    pub(super) fn resident_share(&self) -> f64 {
        let (Some(swap), in_use) = (self.memory.swap, self.in_use()) else {
            return 1.0;
        };
        let used = swap.used_of(in_use);
        match used > swap.ram {
            true => swap.ram as f64 / used as f64,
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
        limits::covered_reserve(&self.settings, self.swap_cover())
    }

    pub(super) fn lent_to_builds(&self) -> u64 {
        limits::lent_to_builds(&self.settings, self.swap_cover())
    }

    pub(super) fn planned_overrun(&self, lent: u64) -> Overrun {
        limits::planned_overrun(&self.settings, self.swap_cover(), lent)
    }

    /// What free swap may hold of the running work's reservations, as the
    /// daemon weighs it.
    fn swap_cover(&self) -> limits::SwapCover {
        let counted = capacity::Agents::count(self.activities());
        limits::SwapCover {
            free: self.free_swap().unwrap_or(0),
            plans: self.overlapping.may_plan(),
            reserved: limits::Reserved::of(&counted),
        }
    }
}
