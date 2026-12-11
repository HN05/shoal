use std::{str::FromStr, sync::Mutex, time::Duration};

use backon::ExponentialBuilder;
use hyper::{HeaderMap, StatusCode};
use shoal_time::UnixTime;
use std::sync::Arc;

use crate::clock::Clock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    RateLimited,
    Overloaded,
    ServerError,
    Unreachable,
    /// The account's quota is spent, as OpenAI's `insufficient_quota` says
    /// even on a 429: waiting does not refill it, so no retry fixes it, but
    /// the agent's turn ends on it.
    Exhausted,
    Other,
}

impl Failure {
    pub(crate) fn of_status(status: StatusCode) -> Option<Self> {
        Some(match status.as_u16() {
            100..=399 => return None,
            429 => Self::RateLimited,
            503 | 529 => Self::Overloaded,
            500 | 502 | 504 => Self::ServerError,
            _ => Self::Other,
        })
    }

    pub fn limits(self) -> bool {
        matches!(self, Self::RateLimited | Self::Exhausted)
    }

    pub fn retryable(self) -> bool {
        !matches!(self, Self::Exhausted | Self::Other)
    }

    /// The failure an HTTP failure's body names, over the one its status
    /// does: a spent quota, which no wait refills, whatever the status says.
    pub(crate) fn of_error(self, error: Option<&serde_json::Value>) -> Self {
        if error.is_some_and(crate::stream::spends_quota) {
            Self::Exhausted
        } else {
            self
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Policy {
    pub waits: ExponentialBuilder,
    pub budget: Duration,
}

pub(crate) const POLICY: Policy = Policy {
    waits: ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30)),
    budget: Duration::from_secs(5 * 60),
};

impl Policy {
    pub(crate) fn backoff(&self, attempt: u32) -> Duration {
        shoal_retry::delay_before(self.waits, attempt)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bound {
    Unbounded,
    Within(Duration),
    GivenUp,
}

/// The upstream's current outage, which every request shares: once a
/// request gave up on it, requests fail at once instead of each waiting it
/// out again. A spent quota is one too, though no request waits on it, so
/// the next answer reports that it ended.
pub(crate) struct Outage {
    policy: Policy,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

#[derive(Default)]
enum State {
    #[default]
    Up,
    Down(Duration),
    GivenUp,
    Spent,
}

impl Outage {
    pub(crate) fn new(policy: Policy, clock: Arc<dyn Clock>) -> Self {
        Self {
            policy,
            clock,
            state: Mutex::new(State::Up),
        }
    }

    pub(crate) fn next_wait(
        &self,
        attempt: u32,
        retry_after: Option<Duration>,
    ) -> Option<Duration> {
        // Read under the lock, so concurrent failures see the outage start
        // in the order they record it.
        let mut state = self.state.lock().unwrap();
        let now = self.clock.now();
        let started = match *state {
            State::Up | State::Spent => now,
            State::Down(started) => started,
            State::GivenUp => return None,
        };
        let wait = retry_after.unwrap_or_else(|| self.policy.backoff(attempt));
        let fits = self
            .policy
            .budget
            .checked_sub(now.saturating_sub(started))
            .is_some_and(|remaining| wait <= remaining);
        *state = if fits {
            State::Down(started)
        } else {
            State::GivenUp
        };
        fits.then_some(wait)
    }

    pub(crate) fn bound(&self) -> Bound {
        match *self.state.lock().unwrap() {
            State::Up | State::Spent => Bound::Unbounded,
            State::Down(started) => {
                let elapsed = self.clock.now().saturating_sub(started);
                Bound::Within(self.policy.budget.saturating_sub(elapsed))
            }
            State::GivenUp => Bound::GivenUp,
        }
    }

    pub(crate) fn given_up(&self) -> bool {
        matches!(*self.state.lock().unwrap(), State::GivenUp)
    }

    pub(crate) fn spent(&self) {
        let mut state = self.state.lock().unwrap();
        if matches!(*state, State::Up) {
            *state = State::Spent;
        }
    }

    pub(crate) fn ended(&self) {
        *self.state.lock().unwrap() = State::Up;
    }
}

/// The wait an upstream error's reset time asks for at `now`, as a usage
/// limit gives it: `resets_in_seconds`, or `resets_at` in Unix seconds.
pub(crate) fn error_wait(error: &serde_json::Value, now: UnixTime) -> Option<Duration> {
    if let Some(seconds) = error["resets_in_seconds"].as_u64() {
        return Some(Duration::from_secs(seconds));
    }
    let reset = UnixTime::from_seconds(error["resets_at"].as_i64()?);
    Some(reset.duration_since(now))
}

/// The wait at `now` until Anthropic's subscription usage limit resets,
/// which its `anthropic-ratelimit-unified-reset` header gives in Unix
/// seconds, when that limit refused the request, as its
/// `anthropic-ratelimit-unified-status` of `rejected` says. Every response
/// names the reset, whether or not the limit is reached.
pub(crate) fn usage_limit_reset(headers: &HeaderMap, now: UnixTime) -> Option<Duration> {
    let status = headers.get("anthropic-ratelimit-unified-status")?;
    if status.as_bytes() != b"rejected" {
        return None;
    }
    let reset = header_seconds(headers, "anthropic-ratelimit-unified-reset")?;
    Some(UnixTime::from_seconds(reset).duration_since(now))
}

pub(crate) fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    header_seconds(headers, "retry-after").map(Duration::from_secs)
}

fn header_seconds<T: FromStr>(headers: &HeaderMap, name: &str) -> Option<T> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests;
