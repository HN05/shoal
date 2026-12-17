//! What this machine's pauses free, from which it offers pauses or stops
//! commands instead. `docs/design/queue.md` gives the rule under Paused
//! commands.
use std::time::{Duration, Instant};

use super::AgentQueue;

/// The weight of each new pause in the running share.
const NEWEST_WEIGHT: f64 = 0.25;

/// How many pauses the share reads before it judges the machine.
const ENOUGH: u32 = 3;

/// The share of what it held that a pause must free on average.
const FREES_ENOUGH: f64 = 0.5;

/// How long the share stands after the latest pause it read. A machine
/// that stopped pausing measures no more pauses, so it tries them again
/// once its last ones are this old.
const STANDS_FOR: Duration = Duration::from_secs(24 * 3600);

/// The running share of what this machine's pauses freed of what each
/// paused command held in RAM.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PauseYields {
    share: f64,
    pauses: u32,
    latest: Option<Instant>,
}

impl PauseYields {
    /// Count a pause at `now` that freed `freed` of the `held` bytes in
    /// RAM.
    pub fn count(self, held: u64, freed: u64, now: Instant) -> Self {
        if held == 0 {
            return self;
        }
        let this = (freed.min(held) as f64) / held as f64;
        let current = self.standing(now);
        let share = match current.pauses {
            0 => this,
            _ => current.share * (1.0 - NEWEST_WEIGHT) + this * NEWEST_WEIGHT,
        };
        Self {
            share,
            pauses: current.pauses.saturating_add(1),
            latest: Some(now),
        }
    }

    /// Whether a pause frees enough on this machine at `now`: unless enough
    /// recent pauses freed less than half of what they held on average.
    pub fn free_enough(self, now: Instant) -> bool {
        let current = self.standing(now);
        current.pauses < ENOUGH || current.share >= FREES_ENOUGH
    }

    /// The share at `now`, forgotten once its latest pause is too old.
    fn standing(self, now: Instant) -> Self {
        let stands = (self.latest).is_some_and(|latest| now.duration_since(latest) < STANDS_FOR);
        match stands {
            true => self,
            false => Self::default(),
        }
    }
}

impl AgentQueue {
    /// Count a pause that freed `freed` of the `held` bytes the command
    /// held in RAM.
    pub fn count_pause(&self, held: u64, freed: u64) {
        let mut yields = self.pause_yields.lock().unwrap();
        *yields = yields.count(held, freed, Instant::now());
    }

    /// Of the `room` this machine has for paused commands' memory, what
    /// pauses may fill now: none while its pauses free too little, so
    /// displacement and protection stop commands instead.
    pub fn pause_room(&self, room: u64) -> u64 {
        let yields = *self.pause_yields.lock().unwrap();
        match yields.free_enough(Instant::now()) {
            true => room,
            false => 0,
        }
    }
}

#[cfg(test)]
mod tests;
