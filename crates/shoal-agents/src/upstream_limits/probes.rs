//! When the daemon probes a standing upstream limit, sending a request it
//! refused again, so usage that returns before the named reset is found
//! while every agent of the key is held. `docs/design/queue.md` says why.
use std::time::Duration;

use super::standing::{Attempts, Key, Met, Route};
use crate::time::UnixTime;

/// How long after a key's last attempt, a refusal or a probe, it is
/// probed, and how close to its limit's end it is no longer probed. Like
/// [`super::UNNAMED_LIMIT_FOR`], it is a fixed value.
pub const PROBE_EVERY: Duration = Duration::from_secs(10 * 60);

/// The longest random wait before a due probe goes, so that two machines
/// of a hub whose probes of a key come due together seldom both send one.
pub const PROBE_SPREAD: Duration = Duration::from_secs(60);

/// The wait before a due probe goes, for `spread` in `[0, 1)`.
pub fn probe_delay(spread: f64) -> Duration {
    PROBE_SPREAD.mul_f64(spread)
}

/// When to probe `key`, whose limit `met` stands, last tried as `attempts`
/// says: once its last attempt is [`PROBE_EVERY`] old, or at the later
/// time its last refusal's `Retry-After` names. None when `kept` says no
/// request of the key is kept to send, when its proxy sends each agent's
/// own login, which the daemon cannot, or when the probe would come within
/// [`PROBE_EVERY`] of the limit's end, which lifts it anyway.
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
