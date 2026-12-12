use std::time::Duration;

use shoal_protocol::time::UnixTime;

use crate::outside_memory::{self, Origin, Series};
use crate::queue::replay::{Outside, STEP};

/// How far apart the replay's readings of memory outside Shoal lie at most.
const GAP: Duration = STEP.saturating_mul(2);

/// Memory outside Shoal's work as a replay follows it: what it grew by,
/// and the origins its margin reads, as the overload monitor keeps them.
pub(super) struct Followed {
    growth: Vec<(UnixTime, u64)>,
    series: Series,
    origins: Vec<Origin>,
    /// When the replay last read it.
    read: Option<UnixTime>,
}

impl Followed {
    pub(super) fn new(outside: Outside) -> Self {
        Self {
            growth: outside.growth,
            series: Series::default(),
            origins: outside.before,
            read: None,
        }
    }

    /// How far it grew by `now`.
    pub(super) fn growth(&self, now: UnixTime) -> u64 {
        (self.growth.iter().rev())
            .find(|(at, _)| *at <= now)
            .map_or(0, |(_, growth)| *growth)
    }

    /// Whether its recorded growth changes after the replay last read it.
    pub(super) fn unread(&self) -> bool {
        (self.growth.last()).is_some_and(|(at, _)| self.read.is_none_or(|read| *at > read))
    }

    /// Read it at `now`, keeping the origins whose horizon that ends.
    pub(super) fn follow(&mut self, now: UnixTime) {
        self.read = Some(now);
        let growth = self.growth(now);
        let ended = self.series.observe(now, Some(growth), GAP);
        self.origins.extend(ended);
    }

    /// The margin admission keeps free for it at `now`.
    pub(super) fn margin(&self, now: UnixTime) -> u64 {
        outside_memory::kept_margin(self.origins.iter(), now)
    }
}
