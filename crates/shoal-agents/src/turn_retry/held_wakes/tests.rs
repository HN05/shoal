use std::time::Duration;

use super::*;
use crate::turn_retry::store::{Recorded, StoredRetry};

fn retry(failure: TurnFailure, delivered: bool, resets_at: Option<i64>) -> Recorded {
    Recorded {
        space: "work".into(),
        execution: "agent".into(),
        delivered,
        retry: StoredRetry {
            failure,
            attempt: 1,
            due_at: UnixTime::from_seconds(1_000),
            resets_at: resets_at.map(UnixTime::from_seconds),
            limit: None,
        },
    }
}

/// A pending rate-limited retry waits for its known reset until a margin
/// past it; any other retry waits for none.
#[test]
fn a_rate_limited_retry_waits_until_a_margin_past_its_reset() {
    let reset = 1_000;
    let at =
        |seconds: u64| UnixTime::from_seconds(reset) + RESET_MARGIN - Duration::from_secs(seconds);
    let limited = retry(TurnFailure::RateLimited, false, Some(reset));
    assert!(waits_past_reset(&limited, at(1)));
    assert!(!waits_past_reset(&limited, at(0)));
    assert!(!waits_past_reset(
        &retry(TurnFailure::RateLimited, true, Some(reset)),
        at(1)
    ));
    assert!(!waits_past_reset(
        &retry(TurnFailure::Overloaded, false, Some(reset)),
        at(1)
    ));
    assert!(!waits_past_reset(
        &retry(TurnFailure::RateLimited, false, None),
        at(1)
    ));
}
