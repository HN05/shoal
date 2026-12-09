use super::*;
use shoal_protocol::executions::AccountFingerprint;
use std::time::Duration;

fn gateway() -> UpstreamAccount {
    UpstreamAccount {
        upstream: "https://gateway".into(),
        account: AccountFingerprint::of_digest("a1".into()),
    }
}

fn on(model: &str) -> Key {
    Key {
        route: Route::Account(gateway()),
        model: Some(model.into()),
    }
}

/// A limit `met` of this machine's own proxies, standing.
fn here(met: Met) -> Standing {
    Standing { met, by: None }
}

fn until(seconds: i64) -> Met {
    Met {
        limit: ServiceLimit::RateLimited,
        until: UnixTime::from_seconds(seconds),
        api: None,
    }
}

#[test]
fn a_limit_stands_until_its_named_end_or_for_a_while_without_one() {
    let now = UnixTime::from_seconds(1_000);
    let wait = Duration::from_secs(60);
    let named = UpstreamLimit {
        limit: ServiceLimit::RateLimited,
        until: Some(UnixTime::from_seconds(5_000)),
        retry_at: None,
        key: LimitKey::default(),
        api: Some(UpstreamApi::OpenAiResponses),
    };
    let met = Met::of(&named, now, wait);
    assert_eq!(
        (met.until, met.api),
        (UnixTime::from_seconds(5_000), named.api)
    );
    let unnamed = UpstreamLimit {
        until: None,
        retry_at: None,
        ..named
    };
    assert_eq!(Met::of(&unnamed, now, wait).until, now + wait);
}

#[test]
fn a_key_without_an_account_is_its_tools_on_this_machine() {
    let own = LimitKey {
        account: None,
        model: Some("opus".into()),
    };
    assert_eq!(
        Key::of(own.clone(), Some("claude".into())),
        Some(Key {
            route: Route::Tool("claude".into()),
            model: Some("opus".into()),
        })
    );
    assert_eq!(Key::of(own, None), None);
    let keyed = LimitKey {
        account: Some(gateway()),
        model: Some("glm-5.3".into()),
    };
    assert_eq!(Key::of(keyed, None), Some(on("glm-5.3")));
}

#[test]
fn an_answer_lifts_only_the_limits_of_its_own_key_on_every_execution() {
    let mut limits = Limits::default();
    let (first, second) = (ExecutionId::from("first"), ExecutionId::from("second"));
    limits.keep(&first, None, on("glm-5.3"), until(5_000), UnixTime::EPOCH);
    limits.keep(&second, None, on("glm-5.3"), until(6_000), UnixTime::EPOCH);
    limits.keep(&second, None, on("gpt-5.5"), until(7_000), UnixTime::EPOCH);
    let lifted = limits.lift(&on("glm-5.3"), None, UnixTime::EPOCH);
    assert_eq!(lifted.len(), 2);
    let standing = limits.standing(UnixTime::from_seconds(1_000));
    assert_eq!(
        standing,
        HashMap::from([(on("gpt-5.5"), here(until(7_000)))])
    );
}

#[test]
fn of_a_keys_limits_the_longest_standing_one_counts_until_it_ends() {
    let mut limits = Limits::default();
    let (first, second) = (ExecutionId::from("first"), ExecutionId::from("second"));
    limits.keep(&first, None, on("opus"), until(5_000), UnixTime::EPOCH);
    limits.keep(&second, None, on("opus"), until(3_000), UnixTime::EPOCH);
    limits.keep(&second, None, on("haiku"), until(1_000), UnixTime::EPOCH);
    let standing = limits.standing(UnixTime::from_seconds(1_000));
    assert_eq!(standing, HashMap::from([(on("opus"), here(until(5_000)))]));
}

#[test]
fn a_gone_proxys_limits_go_while_its_last_key_stays_for_its_restore() {
    let mut limits = Limits::default();
    let execution = ExecutionId::from("e");
    let tool = Agent::from("claude");
    limits.keep(
        &execution,
        Some(&tool),
        on("opus"),
        until(5_000),
        UnixTime::EPOCH,
    );
    assert_eq!(limits.account(&tool), Some(&gateway()));
    assert_eq!(limits.forget(&execution), [(on("opus"), until(5_000))]);
    assert_eq!(limits.last(&execution), Some(&on("opus")));
    limits.forget_execution(&execution);
    assert_eq!(limits.last(&execution), None);
}

#[test]
fn a_keys_last_attempt_is_its_later_refusal_or_probe() {
    let mut limits = Limits::default();
    let execution = ExecutionId::from("e");
    limits.keep(&execution, None, on("opus"), until(9_000), UnixTime::EPOCH);
    limits.refused(&on("opus"), UnixTime::from_seconds(1_000), None);
    limits.probed(&on("opus"), UnixTime::from_seconds(1_600));
    let attempts = limits.attempts(&on("opus")).copied().unwrap();
    assert_eq!(attempts.last(), UnixTime::from_seconds(1_600));
    // A refusal reported late counts from when it came, not before.
    let retry_at = Some(UnixTime::from_seconds(4_000));
    limits.refused(&on("opus"), UnixTime::from_seconds(2_000), retry_at);
    let attempts = limits.attempts(&on("opus")).copied().unwrap();
    assert_eq!(
        (attempts.last(), attempts.retry_at),
        (UnixTime::from_seconds(2_000), retry_at)
    );
    // A later refusal without a Retry-After, or with a sooner one, leaves
    // the time the earlier one named.
    limits.refused(&on("opus"), UnixTime::from_seconds(2_100), None);
    let sooner = Some(UnixTime::from_seconds(3_000));
    limits.refused(&on("opus"), UnixTime::from_seconds(2_200), sooner);
    let attempts = limits.attempts(&on("opus")).copied().unwrap();
    assert_eq!(attempts.retry_at, retry_at);
}

#[test]
fn a_lifted_or_lapsed_key_forgets_its_attempts_and_probe_request() {
    let mut limits = Limits::default();
    let execution = ExecutionId::from("e");
    for (model, end) in [("opus", 9_000), ("haiku", 2_000)] {
        limits.keep(&execution, None, on(model), until(end), UnixTime::EPOCH);
        limits.refused(&on(model), UnixTime::from_seconds(1_000), None);
    }
    let chosen = [(on("opus"), execution.clone()), (on("haiku"), execution)];
    limits.choose_probe_requests(chosen.into_iter().collect());
    assert_eq!(
        limits.forget_lapsed(UnixTime::from_seconds(3_000)),
        [on("haiku")]
    );
    assert!(limits.attempts(&on("haiku")).is_none());
    assert!(limits.probe_request(&on("opus")).is_some());
    limits.lift(&on("opus"), None, UnixTime::EPOCH);
    assert!(limits.attempts(&on("opus")).is_none() && limits.probe_request(&on("opus")).is_none());
}
