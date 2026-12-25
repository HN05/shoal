use std::time::Duration;

use shoal_protocol::time::UnixTime;

use crate::outside_memory::{self, Origin, Series};
use crate::queue::replay::{Outside, STEP};

const GAP: Duration = STEP.saturating_mul(2);

pub(super) struct Followed {
    growth: Vec<(UnixTime, u64)>,
    series: Series,
    origins: Vec<Origin>,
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

    pub(super) fn growth(&self, now: UnixTime) -> u64 {
        (self.growth.iter().rev())
            .find(|(at, _)| *at <= now)
            .map_or(0, |(_, growth)| *growth)
    }

    pub(super) fn unread(&self) -> bool {
        (self.growth.last()).is_some_and(|(at, _)| self.read.is_none_or(|read| *at > read))
    }

    pub(super) fn follow(&mut self, now: UnixTime) {
        self.read = Some(now);
        let growth = self.growth(now);
        let ended = self.series.observe(now, Some(growth), GAP);
        self.origins.extend(ended);
    }

    pub(super) fn margin(&self, now: UnixTime) -> u64 {
        outside_memory::kept_margin(self.origins.iter(), now)
    }
}
