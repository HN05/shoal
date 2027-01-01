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

const KEPT_UNITS: usize = 1000;

#[derive(Default)]
pub struct SlowRecord {
    units: Mutex<VecDeque<SlowUnit>>,
    lines: Mutex<LogLimit>,
    running: running::RunningUnits,
}

impl SlowRecord {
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

    #[cfg(any(test, feature = "test-support"))]
    pub fn keep(&self, slow: SlowUnit) {
        self.push(slow);
    }

    fn push(&self, slow: SlowUnit) {
        let mut units = self.units.lock().unwrap();
        if units.len() == KEPT_UNITS {
            units.pop_front();
        }
        units.push_back(slow);
    }

    pub fn running_for(&self, space: &SpaceId) -> Vec<RunningUnit> {
        self.running.of_space(space)
    }

    pub fn newest_first(&self) -> Vec<SlowUnit> {
        self.read(None, |_| true)
    }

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
