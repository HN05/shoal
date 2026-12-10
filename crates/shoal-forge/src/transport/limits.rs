use std::time::Duration;

use shoal_time::UnixTime;

use crate::transport::response::Headed;

const DEFAULT_WAIT: Duration = Duration::from_secs(60);
/// A header that asks for a longer wait is malformed rather than a limit.
const MAX_WAIT: Duration = Duration::from_secs(3600);
/// A reset header above this counts Unix seconds rather than seconds from now.
const UNIX_RESET: i64 = 1_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimited {
    pub host: String,
    pub limit: Option<&'static str>,
    pub until: UnixTime,
}

impl RateLimited {
    pub fn wait_from(&self, now: UnixTime) -> Duration {
        self.until.duration_since(now)
    }
}

impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let wait = self.wait_from(UnixTime::now()).as_secs().max(1);
        match self.limit {
            Some(limit) => write!(
                f,
                "{} limits {limit} requests for another {wait} seconds",
                self.host
            ),
            None => write!(
                f,
                "{} limits requests for another {wait} seconds",
                self.host
            ),
        }
    }
}

impl std::error::Error for RateLimited {}

pub fn rate_limited(error: &anyhow::Error) -> Option<&RateLimited> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<RateLimited>())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Limit {
    Paused(UnixTime),
    Refused(UnixTime),
    Exhausted(UnixTime),
}

impl Limit {
    pub fn until(&self) -> UnixTime {
        match self {
            Self::Paused(until) | Self::Refused(until) | Self::Exhausted(until) => *until,
        }
    }
}

pub(crate) fn limit(response: &impl Headed, now: UnixTime) -> Option<Limit> {
    let header = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| response.header(name))
            .map(str::trim)
    };
    let seconds_from_now = |seconds: u64| now + Duration::from_secs(seconds);
    let retry_after = header(&["retry-after"])
        .and_then(|value| value.parse::<u64>().ok())
        .map(seconds_from_now);
    let remaining = header(&["x-ratelimit-remaining", "ratelimit-remaining"])
        .and_then(|value| value.parse::<u64>().ok());
    let reset = header(&["x-ratelimit-reset", "ratelimit-reset"])
        .and_then(|value| value.parse::<i64>().ok())
        .and_then(|reset| {
            if reset > UNIX_RESET {
                Some(UnixTime::from_seconds(reset))
            } else {
                u64::try_from(reset).ok().map(seconds_from_now)
            }
        });
    let bounded = |until: UnixTime| until.clamp(now + Duration::from_secs(1), now + MAX_WAIT);
    // GitHub refuses with 403 as well; only a limit header tells it from a
    // permission error.
    let refused = response.status() == 429
        || (response.status() == 403 && (retry_after.is_some() || remaining == Some(0)));
    if refused {
        return Some(match (retry_after, reset) {
            (None, Some(reset)) if remaining == Some(0) => Limit::Refused(bounded(reset)),
            (Some(until), _) | (None, Some(until)) => Limit::Paused(bounded(until)),
            (None, None) => Limit::Paused(bounded(now + DEFAULT_WAIT)),
        });
    }
    (remaining == Some(0))
        .then_some(reset)
        .flatten()
        .map(|reset| Limit::Exhausted(bounded(reset)))
}

#[cfg(test)]
mod tests;
