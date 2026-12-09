use proptest::prelude::*;
use shoal_protocol::agent::Agent;
use shoal_protocol::executions::{AccountFingerprint, ServiceLimit, UpstreamAccount};

use super::*;

const MINUTE: i64 = 60;

fn keyed() -> Key {
    Key {
        route: Route::Account(UpstreamAccount {
            upstream: "https://gateway".into(),
            account: AccountFingerprint::of_digest("a1".into()),
        }),
        model: Some("glm-5.3".into()),
    }
}

fn until(minutes: i64) -> Met {
    Met {
        limit: ServiceLimit::RateLimited,
        until: at(minutes),
        api: None,
    }
}

fn at(minutes: i64) -> UnixTime {
    UnixTime::from_seconds(1_000_000 + minutes * MINUTE)
}

fn refused(minutes: i64) -> Attempts {
    Attempts {
        refused: at(minutes),
        retry_at: None,
        probed: None,
    }
}

#[test]
fn a_key_is_probed_ten_minutes_after_its_last_attempt() {
    let met = until(24 * 60);
    assert_eq!(
        next_probe(&keyed(), &met, Some(&refused(0)), true),
        Some(at(10))
    );
    let probed = Attempts {
        probed: Some(at(30)),
        ..refused(0)
    };
    assert_eq!(
        next_probe(&keyed(), &met, Some(&probed), true),
        Some(at(40))
    );
}

#[test]
fn a_later_retry_after_pushes_the_probe_to_its_time() {
    let attempts = Attempts {
        retry_at: Some(at(45)),
        ..refused(0)
    };
    let met = until(24 * 60);
    assert_eq!(
        next_probe(&keyed(), &met, Some(&attempts), true),
        Some(at(45))
    );
    let sooner = Attempts {
        retry_at: Some(at(5)),
        ..refused(0)
    };
    assert_eq!(
        next_probe(&keyed(), &met, Some(&sooner), true),
        Some(at(10))
    );
}

#[test]
fn no_probe_comes_within_ten_minutes_of_the_reset() {
    assert_eq!(
        next_probe(&keyed(), &until(20), Some(&refused(0)), true),
        Some(at(10))
    );
    assert_eq!(
        next_probe(&keyed(), &until(19), Some(&refused(0)), true),
        None
    );
}

#[test]
fn a_key_without_a_kept_request_or_its_own_key_is_not_probed() {
    let met = until(24 * 60);
    assert_eq!(next_probe(&keyed(), &met, Some(&refused(0)), false), None);
    let own_login = Key {
        route: Route::Tool(Agent::from("claude")),
        ..keyed()
    };
    assert_eq!(next_probe(&own_login, &met, Some(&refused(0)), true), None);
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_probe_waits_for_its_interval_and_retry_after_and_stays_clear_of_the_reset(
        refused_at in 0..200i64,
        probed_at in proptest::option::of(0..200i64),
        retry_at in proptest::option::of(0..400i64),
        end in 0..400i64,
    ) {
        let attempts = Attempts {
            refused: at(refused_at),
            retry_at: retry_at.map(at),
            probed: probed_at.map(at),
        };
        let met = until(end);
        if let Some(next) = next_probe(&keyed(), &met, Some(&attempts), true) {
            prop_assert!(next >= attempts.last() + PROBE_EVERY);
            prop_assert!(attempts.retry_at.is_none_or(|retry_at| next >= retry_at));
            prop_assert!(next + PROBE_EVERY <= met.until);
        }
    }
}
