//! The lid, the user's last input and the idle sleep timer, from the values
//! macOS's IOKit holds of them, and how long a reading of the timer serves.
use std::time::{Duration, Instant};

use super::Lid;

/// The lid, from the root power domain's `AppleClamshellState` and
/// `AppleClamshellCausesSleep`; none on a Mac without one, which has no
/// `AppleClamshellState`. A closed lid that does not sleep the Mac, as with
/// an external display, is docked.
pub(super) fn lid(state: Option<bool>, causes_sleep: Option<bool>) -> Option<Lid> {
    Some(Lid {
        closed: state?,
        docked: causes_sleep == Some(false),
    })
}

/// How long ago the user's last input came, from `HIDIdleTime`'s
/// nanoseconds; none for a negative count.
pub(super) fn idle_time(nanoseconds: i64) -> Option<Duration> {
    Some(Duration::from_nanos(u64::try_from(nanoseconds).ok()?))
}

/// The idle time after which the system sleeps, from the active power
/// settings' `System Sleep Timer` in minutes; none when it never sleeps for
/// idleness.
pub(super) fn sleep_timer(minutes: Option<i64>) -> Option<Duration> {
    let minutes = u64::try_from(minutes?)
        .ok()
        .filter(|&minutes| minutes > 0)?;
    Some(Duration::from_secs(minutes.saturating_mul(60)))
}

/// How long a reading of the idle sleep timer serves: it changes only when
/// the user changes the power settings or the Mac changes power source.
const TIMER_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// The idle sleep timer as read at `read_at`.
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
    /// Whether the reading still serves at `now`, before `TIMER_LIFETIME`
    /// has passed since it was read.
    pub(super) fn fresh_at(self, now: Instant) -> bool {
        now.saturating_duration_since(self.read_at) < TIMER_LIFETIME
    }
}

#[cfg(test)]
mod tests;
