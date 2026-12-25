use std::time::Duration;

use super::standing::{Attempts, Key, Met, Route};
use crate::time::UnixTime;

pub const PROBE_EVERY: Duration = Duration::from_secs(10 * 60);

/// So that two machines of a hub whose probes of a key come due together seldom
/// both send one.
pub const PROBE_SPREAD: Duration = Duration::from_secs(60);

pub fn probe_delay(spread: f64) -> Duration {
    PROBE_SPREAD.mul_f64(spread)
}

/// `None` when no request of the key is `kept`, when its proxy sends each
/// agent's own login, which the daemon cannot, or when the limit's end, which
/// lifts it anyway, comes within [`PROBE_EVERY`] of the probe.
pub fn next_probe(
    key: &Key,
    met: &Met,
    attempts: Option<&Attempts>,
    kept: bool,
) -> Option<UnixTime> {
    let attempts = attempts.filter(|_| kept && matches!(key.route, Route::Account(_)))?;
    let after = attempts.last() + PROBE_EVERY;
    let next = attempts
        .retry_at
        .map_or(after, |retry_at| retry_at.max(after));
    (next + PROBE_EVERY <= met.until).then_some(next)
}

#[cfg(test)]
mod tests;
