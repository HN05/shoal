use std::time::Duration;

use shoal_core::proxy::Route as ProxyRoute;
use shoal_core::value::Value;
use shoal_protocol::executions::{AccountFingerprint, ServiceLimit, UpstreamAccount};

use super::*;
use crate::upstream_limits::standing::Met;

const MINUTE: Duration = Duration::from_secs(60);

fn now() -> UnixTime {
    UnixTime::from_seconds(1_000_000)
}

fn glm() -> Key {
    Key {
        route: Route::Account(UpstreamAccount {
            upstream: "https://gateway".into(),
            account: AccountFingerprint::of_digest("a1".into()),
        }),
        model: Some("glm-5.3".into()),
    }
}

/// Limits under which glm-5.3 at the gateway stands for a day, last
/// refused `ago`.
fn limited(ago: Duration) -> Limits {
    let mut limits = Limits::default();
    let met = Met {
        limit: ServiceLimit::RateLimited,
        until: now() + 24 * 60 * MINUTE,
        api: None,
    };
    limits.keep(&ExecutionId::from("met"), None, glm(), met, UnixTime::EPOCH);
    limits.refused(
        &glm(),
        UnixTime::from_seconds(now().seconds() - ago.as_secs() as i64),
        None,
    );
    limits
}

/// A queued agent of glm-5.3 through the gateway's keyed proxy: a restore
/// of `execution` when given, else a launch.
fn queued(execution: Option<&str>) -> QueuedSender {
    QueuedSender {
        entry: execution.unwrap_or("launch").to_owned().into(),
        execution: execution.map(ExecutionId::from),
        tool: "codex".into(),
        model: Some("glm-5.3".into()),
        route: ProxyRoute::Keyed {
            upstream: "https://gateway".into(),
        },
        key: Some(Value::Written("key".into())),
    }
}

fn executions(chosen: &[Chosen]) -> Vec<&str> {
    chosen
        .iter()
        .map(|chosen| chosen.execution.as_str())
        .collect()
}

#[test]
fn the_held_restores_of_a_keyed_proxy_are_candidates_in_queue_order() {
    let own_login = QueuedSender {
        route: ProxyRoute::OwnLogin,
        ..queued(Some("own-login"))
    };
    let keyless = QueuedSender {
        key: None,
        ..queued(Some("keyless"))
    };
    let senders = [
        queued(None),
        own_login,
        queued(Some("first")),
        keyless,
        queued(Some("second")),
    ];
    let held = held_restores(&limited(MINUTE), &senders, now());
    assert_eq!(executions(&held), ["first", "second"]);
    assert!(held.iter().all(|chosen| chosen.key == glm()));
}

#[test]
fn a_key_probes_with_the_first_candidate_that_kept_a_request_of_it() {
    let candidates = held_restores(
        &limited(MINUTE),
        &[queued(Some("first")), queued(Some("second"))],
        now(),
    );
    let chosen = first_kept(candidates.clone(), |execution, key| {
        execution.as_str() == "second" && *key == glm().limit_key().unwrap()
    });
    assert_eq!(executions(&chosen), ["second"]);
    assert_eq!(
        executions(&first_kept(candidates.clone(), |_, _| true)),
        ["first"]
    );
    assert!(first_kept(candidates, |_, _| false).is_empty());
}

#[test]
fn only_a_probe_whose_time_came_is_due() {
    for (ago, due_now) in [(11 * MINUTE, true), (5 * MINUTE, false)] {
        let mut limits = limited(ago);
        let candidates = held_restores(&limits, &[queued(Some("first"))], now());
        let requests = (candidates.iter())
            .map(|chosen| (chosen.key.clone(), chosen.execution.clone()))
            .collect();
        limits.choose_probe_requests(requests);
        let due = due(&limits, candidates, now());
        assert_eq!(!due.is_empty(), due_now, "last refused {ago:?} ago");
    }
}
