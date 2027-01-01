use std::time::Duration;

use serde::Serialize;
use shoal_ids::queue_entry_ids::QueueEntryId;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    #[default]
    Estimates,
    Feedback,
    /// `shoal_schedule::plan`, by what each build is forecast to need over
    /// time.
    Planned,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reaction {
    pub delay: Duration,
    pub paging: Option<u64>,
    pub pause_frees: f64,
    pub tokens: bool,
    /// How long each forecast takes to make, one after another.
    pub forecasting: Duration,
}

impl Default for Reaction {
    fn default() -> Self {
        Self {
            delay: Duration::ZERO,
            paging: None,
            pause_frees: 1.0,
            tokens: false,
            forecasting: Duration::ZERO,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follows {
    pub work: QueueEntryId,
    pub gap: Duration,
}
