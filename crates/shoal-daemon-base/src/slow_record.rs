//! The slow record: the daemon's last slow units of work, kept in memory,
//! each also written to the log. `docs/design/daemon.md` says what it
//! keeps and why.
use std::{collections::VecDeque, sync::Mutex, time::Duration};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    profile::Tally,
    running_units::RunningUnit,
    slow_units::{SlowUnit, THRESHOLD},
    time::UnixTime,
};
use tokio::time::Instant;

use crate::log;
use log_lines::LogLimit;

pub use shoal_protocol::profile::{Waiting, current_wait, waits_for};
pub use units::{ActsFor, Counted, Owner, Timing, Unit};

mod log_lines;
mod running;
#[cfg(test)]
pub(crate) mod test_support;
mod units;

/// How many slow units the record keeps, dropping the oldest.
const KEPT: usize = 1000;

/// The last slow units, oldest first, and how their log lines are limited.
/// The daemon keeps one, which every service that times its work shares.
#[derive(Default)]
pub struct SlowRecord {
    units: Mutex<VecDeque<SlowUnit>>,
    lines: Mutex<LogLimit>,
    running: running::RunningUnits,
}

impl SlowRecord {
    /// Keep `unit` and log it when `total` passes the threshold.
    fn finish(&self, unit: Unit, space: Option<SpaceId>, total: Duration, tally: &Tally) {
        if total <= THRESHOLD {
            return;
        }
        let slow = SlowUnit::new(unit.kind, unit.subject, space, total, tally);
        if let Some(dropped) = self.lines.lock().unwrap().admit(Instant::now()) {
            log!("{}", log_lines::line(&slow, dropped));
        }
        self.push(slow);
    }

    /// Keep `slow`, as a slow unit of work is kept.
    #[cfg(any(test, feature = "test-support"))]
    pub fn keep(&self, slow: SlowUnit) {
        self.push(slow);
    }

    fn push(&self, slow: SlowUnit) {
        let mut units = self.units.lock().unwrap();
        if units.len() == KEPT {
            units.pop_front();
        }
        units.push_back(slow);
    }

    /// The units that act for `space` now and take long, the oldest first,
    /// except the one that asks.
    pub fn running_for(&self, space: &SpaceId) -> Vec<RunningUnit> {
        self.running.of_space(space)
    }

    /// The units it keeps, the newest first.
    pub fn newest_first(&self) -> Vec<SlowUnit> {
        self.read(None, |_| true)
    }

    /// The units that ended at or after `since`, the newest first, of
    /// those that act for no space or for a space `reaches` accepts.
    pub fn read(
        &self,
        since: Option<UnixTime>,
        reaches: impl Fn(&SpaceId) -> bool,
    ) -> Vec<SlowUnit> {
        let units = self.units.lock().unwrap();
        (units.iter().rev())
            .take_while(|unit| since.is_none_or(|since| unit.ended >= since))
            .filter(|unit| unit.space.as_ref().is_none_or(&reaches))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests;
