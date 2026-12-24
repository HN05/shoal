use std::time::Duration;

use serde::Serialize;
use shoal_ids::queue_entry_ids::QueueEntryId;

/// What decides which builds start and give way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    /// The daemon's admission by estimates.
    #[default]
    Estimates,
    /// `shoal_schedule::feedback`, by what the machine is doing.
    Feedback,
}

/// How the simulated machine answers Shoal. The default answers at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reaction {
    /// From a decision to pause or stop work until its memory falls.
    pub delay: Duration,
    /// The bytes a second that move between RAM and swap; a pause without
    /// one moves all it frees at once.
    pub paging: Option<u64>,
    /// The share of a paused run's memory that can leave RAM.
    pub pause_frees: f64,
    /// Whether runs that follow a jobserver give tokens back.
    pub tokens: bool,
}

impl Default for Reaction {
    fn default() -> Self {
        Self {
            delay: Duration::ZERO,
            paging: None,
            pause_frees: 1.0,
            tokens: false,
        }
    }
}

/// The work an arrival waited for on the machine that recorded it: an
/// agent's start or a command's end in its space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follows {
    pub work: QueueEntryId,
    pub gap: Duration,
}
