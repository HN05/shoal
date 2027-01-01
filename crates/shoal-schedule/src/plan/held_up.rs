//! How long waiting work was held up, and when that got too long.
use std::time::Duration;

use shoal_protocol::time::UnixTime;

use super::{
    Need,
    renewed::{demands_differ, exceeds},
};

/// How long work may be held up where nothing says how long it takes.
const WITHOUT_DURATION: Duration = Duration::from_secs(10 * 60);

/// The time one piece of work spent held up, through its retries. Time in
/// which it waits for something it needs, or runs, doesn't count.
#[derive(Debug, Clone, Default)]
pub struct HeldUp {
    total: Duration,
    /// The latest pass that found it held up, none since it last ran.
    seen: Option<UnixTime>,
    overdue_since: Option<UnixTime>,
    /// The first start it was booked for once it was overdue.
    due: Option<UnixTime>,
    /// What it is planned to need since it was overdue.
    planned: Option<Need>,
    grown: bool,
}

impl HeldUp {
    /// Count a pass at `now` that finds the work eligible but waiting. Gives
    /// since when it is overdue: from when it was held up for longer than it
    /// is expected to take.
    pub fn found(&mut self, now: UnixTime, takes: Option<Duration>) -> Option<UnixTime> {
        if let Some(seen) = self.seen.replace(now) {
            self.total += now.duration_since(seen);
        }
        if self.total > takes.unwrap_or(WITHOUT_DURATION) {
            self.overdue_since.get_or_insert(now);
        }
        self.overdue_since
    }

    /// What to plan it for where its newest forecast says `need`. Once it is
    /// overdue, a demand much like the one planned before changes nothing, so
    /// that small renewals never push it back.
    pub fn plans(&mut self, need: Need) -> Need {
        if self.overdue_since.is_none() {
            return need;
        }
        let planned = match self.planned.take() {
            Some(before) if !demands_differ(&before.demand, &need.demand) => Need {
                demand: before.demand,
                ..need
            },
            before => {
                self.grown |= before.is_some_and(|before| exceeds(&need.demand, &before.demand));
                need
            }
        };
        self.planned = Some(planned.clone());
        planned
    }

    /// Whether it was planned to need more at any time since it was overdue.
    pub fn grown(&self) -> bool {
        self.grown
    }

    /// Its start was planned for `at`. The first such start since it became
    /// overdue stays the one it is due at, whatever moves later plans.
    pub fn booked(&mut self, at: UnixTime) {
        if self.overdue_since.is_some() {
            self.due.get_or_insert(at);
        }
    }

    /// Whether it still waits though it was due to start.
    pub fn late(&self, now: UnixTime) -> bool {
        self.due.is_some_and(|due| now >= due)
    }

    /// The work started, or waits for something it needs.
    pub fn interrupted(&mut self) {
        self.seen = None;
        self.overdue_since = None;
        self.due = None;
        self.planned = None;
        self.grown = false;
    }
}

#[cfg(test)]
mod tests {
    use shoal_curves::{Band, Demand, Profile};

    use super::*;

    const START: UnixTime = UnixTime::from_seconds(1_798_000_000);

    fn at(seconds: u64) -> UnixTime {
        START + Duration::from_secs(seconds)
    }

    #[test]
    fn work_is_overdue_once_held_up_for_longer_than_it_takes() {
        let mut held = HeldUp::default();
        let takes = Some(Duration::from_secs(60));
        let found = [0, 60, 65, 70].map(|seconds| held.found(at(seconds), takes));
        assert_eq!(found, [None, None, Some(at(65)), Some(at(65))]);
    }

    #[test]
    fn a_retry_keeps_the_time_held_up_before_without_the_time_it_ran() {
        let mut held = HeldUp::default();
        let takes = Some(Duration::from_secs(60));
        held.found(at(0), takes);
        held.found(at(50), takes);
        held.interrupted();
        let found = [500, 510, 515].map(|seconds| held.found(at(seconds), takes));
        assert_eq!(found, [None, None, Some(at(515))]);
        held.interrupted();
        assert_eq!(held.found(at(900), takes), Some(at(900)));
    }

    #[test]
    fn work_of_unknown_duration_is_overdue_after_ten_minutes() {
        let mut held = HeldUp::default();
        let found = [0, 600, 601].map(|seconds| held.found(at(seconds), None));
        assert_eq!(found, [None, None, Some(at(601))]);
    }

    #[test]
    fn work_is_late_from_the_first_start_booked_once_it_was_overdue() {
        let mut held = HeldUp::default();
        let takes = Some(Duration::from_secs(60));
        held.found(at(0), takes);
        held.booked(at(30));
        assert!(!held.late(at(40)));
        held.found(at(70), takes);
        held.booked(at(100));
        held.booked(at(900));
        assert_eq!(
            [99, 100, 500].map(|now| held.late(at(now))),
            [false, true, true]
        );
        held.interrupted();
        assert!(!held.late(at(500)));
    }

    fn needing(memory: u64, lasts: u64) -> Need {
        let band = Band {
            likely: Profile::flat(memory),
            high: Profile::flat(2 * memory),
        };
        Need {
            demand: Demand {
                memory: band,
                millicores: None,
            },
            lasts: Some(Duration::from_secs(lasts)),
            change: None,
        }
    }

    #[test]
    fn a_renewed_forecast_moves_no_due_time_and_counts_once_it_differs() {
        let mut held = HeldUp::default();
        let mut pass = |seconds, memory, takes| {
            held.found(at(seconds), Some(Duration::from_secs(takes)));
            let need = held.plans(needing(memory, takes));
            held.booked(at(seconds + 100));
            let likely = need.demand.memory.likely.highest();
            (likely, held.grown(), held.late(at(171)))
        };
        assert_eq!(pass(0, 1000, 60), (1000, false, false));
        assert_eq!(pass(50, 1500, 60), (1500, false, false));
        assert_eq!(pass(70, 1000, 60), (1000, false, true));
        assert_eq!(pass(80, 1040, 600), (1000, false, true));
        assert_eq!(pass(90, 800, 600), (800, false, true));
        assert_eq!(pass(95, 1000, 600), (1000, true, true));
        assert_eq!(pass(99, 500, 600), (500, true, true));
    }
}
