//! Limits on waits for the daemon that leave out the time this process was
//! held, as a machine stall holds the daemon and its clients together. A
//! daemon that sends nothing while this process keeps up still runs the
//! limit out.
use std::{future::Future, pin::pin, time::Duration};

use crate::clock::{self, Instant};

/// How often a wait checks that this process keeps up.
const SLICE: Duration = Duration::from_secs(1);

/// How late a slice may end before its lateness counts as a stall, so that
/// ordinary scheduling delays never extend a limit.
const TOLERANCE: Duration = Duration::from_secs(1);

/// A wait that outlasted its limit while this process kept up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elapsed;

impl std::fmt::Display for Elapsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("deadline has elapsed")
    }
}

impl std::error::Error for Elapsed {}

/// `future`'s output, unless `limit` of time this process kept up passes
/// first.
pub async fn timeout<F: Future>(limit: Duration, future: F) -> Result<F::Output, Elapsed> {
    let mut future = pin!(future);
    let mut left = limit;
    loop {
        let slice = left.min(SLICE);
        let started = Instant::now();
        if let Ok(output) = clock::timeout(slice, &mut future).await {
            return Ok(output);
        }
        left = left.saturating_sub(kept_up(slice, started.elapsed()));
        if left.is_zero() {
            return Err(Elapsed);
        }
    }
}

/// The part of a slice that took `took` which counts against a limit.
fn kept_up(slice: Duration, took: Duration) -> Duration {
    took.min(slice + TOLERANCE)
}

#[cfg(test)]
mod tests;
