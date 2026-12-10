//! The delays of Shoal's retries, which each retry takes from a named
//! `backon` policy instead of computing its own.
use std::{future::Future, time::Duration};

use backon::{
    BackoffBuilder, ExponentialBackoff, ExponentialBuilder, Retryable, RetryableWithContext,
};

/// `policy`'s delays, however many retries it allows, each in whole
/// milliseconds: `backon` multiplies them as `f32`, which leaves a remainder
/// of nanoseconds that a timer would round up to another millisecond.
type Endless = std::iter::Map<ExponentialBackoff, fn(Duration) -> Duration>;

/// More delays than any exponential policy yields before it reaches its cap,
/// or `Duration::MAX`.
const GROWTH_LIMIT: u32 = 256;

/// The delay `policy` waits before the `attempt`th retry, counting from 1,
/// for a retry that keeps its own count of attempts, such as in the store. A
/// policy for this has no jitter, so the same attempt always waits as long.
pub fn delay_before(policy: ExponentialBuilder, attempt: u32) -> Duration {
    let taken = attempt.clamp(1, GROWTH_LIMIT) as usize;
    endless(policy)
        .take(taken)
        .last()
        .expect("a policy without a limit yields every delay")
}

fn endless(policy: ExponentialBuilder) -> Endless {
    let whole_millis: fn(Duration) -> Duration = whole_millis;
    policy.without_max_times().build().map(whole_millis)
}

fn whole_millis(delay: Duration) -> Duration {
    let millis = (delay.as_nanos() + 500_000) / 1_000_000;
    u64::try_from(millis).map_or(Duration::MAX, Duration::from_millis)
}

/// Run `attempt` until it succeeds, waiting `policy`'s delays between its
/// failures however many there are.
pub async fn until_ok<T, E, Fut>(policy: ExponentialBuilder, attempt: impl FnMut() -> Fut) -> T
where
    Fut: Future<Output = Result<T, E>>,
{
    match attempt.retry(endless(policy)).await {
        Ok(value) => value,
        Err(_) => unreachable!("a policy without a limit retries until success"),
    }
}

/// [`until_ok`] for an `attempt` that borrows `context` while it runs and
/// hands it back with its outcome.
pub async fn until_ok_with<C, T, E, Fut>(
    policy: ExponentialBuilder,
    context: C,
    attempt: impl FnMut(C) -> Fut,
) -> (C, T)
where
    Fut: Future<Output = (C, Result<T, E>)>,
{
    let retried = attempt.retry(endless(policy)).context(context);
    match retried.await {
        (context, Ok(value)) => (context, value),
        (_, Err(_)) => unreachable!("a policy without a limit retries until success"),
    }
}

/// The delays of a wait that an event ends rather than an attempt's
/// success, such as reconnecting until a link is back: `policy`'s delays
/// without a limit, which start over once the wait ends.
#[derive(Debug)]
pub struct Delays {
    policy: ExponentialBuilder,
    delays: Endless,
}

impl Delays {
    pub fn new(policy: ExponentialBuilder) -> Self {
        Self {
            policy,
            delays: endless(policy),
        }
    }

    /// The next delay, each at least as long as the one before up to the
    /// policy's cap.
    pub fn take(&mut self) -> Duration {
        self.delays
            .next()
            .expect("a policy without a limit yields every delay")
    }

    /// Start over at the policy's first delay.
    pub fn reset(&mut self) {
        self.delays = endless(self.policy);
    }
}

#[cfg(test)]
mod tests;
