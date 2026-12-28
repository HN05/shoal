//! How long waiting work was held up, and when that got too long.
use std::time::Duration;

use shoal_protocol::time::UnixTime;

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
    }
}

#[cfg(test)]
mod tests {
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
}
