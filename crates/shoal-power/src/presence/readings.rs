use std::time::{Duration, Instant};

use super::Lid;

/// A closed lid that does not sleep the Mac, as with an external display,
/// is docked.
pub(super) fn lid(state: Option<bool>, causes_sleep: Option<bool>) -> Option<Lid> {
    Some(Lid {
        closed: state?,
        docked: causes_sleep == Some(false),
    })
}

pub(super) fn idle_time(nanoseconds: i64) -> Option<Duration> {
    Some(Duration::from_nanos(u64::try_from(nanoseconds).ok()?))
}

pub(super) fn sleep_timer(minutes: u64) -> Option<Duration> {
    (minutes > 0).then(|| Duration::from_secs(minutes.saturating_mul(60)))
}

/// How long a reading of the idle sleep timer serves: it changes only when
/// the user changes the power settings or the Mac changes power source.
const TIMER_LIFETIME: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy)]
pub(super) struct TimerReading {
    #[cfg_attr(
        not(target_os = "macos"),
        expect(
            dead_code,
            reason = "only macOS reads the timer; elsewhere only tests build this"
        )
    )]
    pub timer: Option<Duration>,
    pub read_at: Instant,
}

impl TimerReading {
    pub(super) fn fresh_at(self, now: Instant) -> bool {
        now.saturating_duration_since(self.read_at) < TIMER_LIFETIME
    }
}

#[cfg(test)]
mod tests;
