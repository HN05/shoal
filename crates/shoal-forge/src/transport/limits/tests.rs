use super::*;
use crate::transport::response::Response;

fn response(status: u16, headers: &[(&str, &str)]) -> Response {
    Response {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        body: String::new(),
        omitted: 0,
    }
}

#[test]
fn refusals_wait_for_retry_after_then_the_reset_then_a_minute() {
    let now = UnixTime::from_seconds(1_800_000_000);
    assert_eq!(
        limit(&response(429, &[("retry-after", "30")]), now),
        Some(Limit::Paused(now + Duration::from_secs(30)))
    );
    let github = [
        ("x-ratelimit-remaining", "0"),
        ("x-ratelimit-reset", "1800000600"),
    ];
    assert_eq!(
        limit(&response(403, &github), now),
        Some(Limit::Refused(now + Duration::from_secs(600)))
    );
    // GitLab's reset may count seconds from now.
    let gitlab = [("ratelimit-remaining", "0"), ("ratelimit-reset", "45")];
    assert_eq!(
        limit(&response(429, &gitlab), now),
        Some(Limit::Refused(now + Duration::from_secs(45)))
    );
    assert_eq!(
        limit(&response(429, &[]), now),
        Some(Limit::Paused(now + DEFAULT_WAIT))
    );
    assert_eq!(
        limit(&response(429, &[("retry-after", "999999")]), now),
        Some(Limit::Paused(now + MAX_WAIT))
    );
    // GitHub's secondary limit pauses the account even while a count
    // is spent.
    let secondary = [("retry-after", "30"), github[0], github[1]];
    assert_eq!(
        limit(&response(403, &secondary), now),
        Some(Limit::Paused(now + Duration::from_secs(30)))
    );
}

#[test]
fn permission_errors_and_remaining_requests_are_not_limits() {
    let now = UnixTime::from_seconds(1_800_000_000);
    assert_eq!(limit(&response(403, &[]), now), None);
    let remaining = [
        ("x-ratelimit-remaining", "12"),
        ("x-ratelimit-reset", "1800000600"),
    ];
    assert_eq!(limit(&response(200, &remaining), now), None);
    let exhausted = [
        ("x-ratelimit-remaining", "0"),
        ("x-ratelimit-reset", "1800000600"),
    ];
    assert_eq!(
        limit(&response(200, &exhausted), now),
        Some(Limit::Exhausted(now + Duration::from_secs(600)))
    );
}

#[test]
fn limits_are_found_among_an_errors_causes() {
    let limited = RateLimited {
        host: "forge.example".into(),
        limit: None,
        until: UnixTime::from_seconds(1),
    };
    let error = anyhow::Error::new(limited.clone()).context("GET issues/1");
    assert_eq!(rate_limited(&error), Some(&limited));
    assert_eq!(rate_limited(&anyhow::anyhow!("HTTP 404")), None);
}

#[test]
fn a_limit_waits_until_it_ends_and_not_after() {
    let limited = RateLimited {
        host: "forge.example".into(),
        limit: None,
        until: UnixTime::from_seconds(1_600),
    };
    assert_eq!(
        limited.wait_from(UnixTime::from_seconds(1_000)),
        Duration::from_secs(600)
    );
    assert_eq!(
        limited.wait_from(UnixTime::from_seconds(2_000)),
        Duration::ZERO
    );
}
