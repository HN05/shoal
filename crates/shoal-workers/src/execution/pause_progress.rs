//! What a command's pause has freed of its memory in RAM so far.
use std::time::Duration;

use shoal_protocol::runs::pause_is_enough;
use tokio::time::Instant;

/// What a pause freed of the command's RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Freed {
    pub(super) held: u64,
    /// Out of RAM already as the pause began.
    pub(super) swapped: u64,
    pub(super) freed: u64,
    pub(super) took: Duration,
}

/// What a pause that ran its course came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Settled {
    /// What decides whether it was enough. For a scope, both count what was
    /// already in swap, and active page cache.
    pub(super) held: u64,
    pub(super) freed: u64,
    pub(super) ram: Freed,
}

impl Settled {
    pub(super) fn of(held: u64, resident: u64, ram: Freed) -> Self {
        Self {
            held,
            freed: held.saturating_sub(resident),
            ram,
        }
    }

    pub(super) fn is_enough(self) -> bool {
        pause_is_enough(self.held, self.freed)
    }
}

/// How long after the pause a reading first tells. What the command held was
/// read up to a second before it.
const TELLS_AFTER: Duration = Duration::from_secs(1);

/// A pause whose memory has yet to go.
#[derive(Debug, Clone, Copy)]
pub(super) struct Progress {
    began: Instant,
    /// The bytes the command held in RAM as its pause began.
    held: u64,
    swapped: u64,
    latest: Option<Freed>,
}

impl Progress {
    /// For a command that holds `held` in RAM and `swapped` out of it.
    pub(super) fn begin(held: u64, swapped: u64) -> Self {
        Self {
            began: Instant::now(),
            held,
            swapped,
            latest: None,
        }
    }

    /// What it freed, now that `left` is left.
    pub(super) fn freed(&self, left: u64) -> Freed {
        Freed {
            held: self.held,
            swapped: self.swapped,
            freed: self.held.saturating_sub(left),
            took: self.began.elapsed(),
        }
    }

    pub(super) fn read(&mut self, left: u64) {
        let freed = self.freed(left);
        if freed.took >= TELLS_AFTER {
            self.latest = Some(freed);
        }
    }

    /// What it freed by its latest reading, for a pause that ends now. None
    /// before the first, when nothing tells.
    pub(super) fn cut_short(self) -> Option<Freed> {
        self.latest
    }
}

#[cfg(test)]
mod tests;
