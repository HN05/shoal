use std::{sync::Arc, time::Duration};

use super::*;
use crate::tests::{FakeUpstream, RESPONSE_CONTENT, RESPONSE_CREATED, Reply, reply, sse};

/// A refused Codex request, as the proxy kept it.
fn kept() -> StoredRequest {
    serde_json::from_value(serde_json::json!({
        "method": "POST",
        "path_and_query": "/responses",
        "headers": [["content-type", "application/json"], ["x-codex-turn", "7"]],
        "body": r#"{"model":"gpt-5.5","stream":true}"#,
    }))
    .unwrap()
}

async fn probed(reply: impl Fn() -> Reply + Send + Sync + 'static) -> Probed {
    let upstream = FakeUpstream::start(move |_| reply()).await;
    probe(&upstream.url(""), &kept()).await
}

#[tokio::test]
async fn a_probe_goes_with_the_upstreams_key_and_its_requests_own_headers() {
    let upstream =
        FakeUpstream::start(|_| sse(&format!("{RESPONSE_CREATED}{RESPONSE_CONTENT}"))).await;
    let keyed = upstream.url("/v1").with_key("proxy-key").unwrap();
    assert_eq!(probe(&keyed, &kept()).await, Probed::Answered);
    let requests = upstream.requests();
    assert_eq!(requests[0].path, "/v1/responses");
    assert_eq!(requests[0].headers["authorization"], "Bearer proxy-key");
    assert_eq!(requests[0].headers["x-codex-turn"], "7");
    assert_eq!(requests[0].body, r#"{"model":"gpt-5.5","stream":true}"#);
}

#[tokio::test]
async fn a_limits_refusal_names_its_reset_and_its_retry_after() {
    let outcome = probed(|| {
        let mut response = reply(
            429,
            r#"{"error":{"type":"usage_limit_reached","resets_in_seconds":7200}}"#,
        );
        (response.headers_mut()).insert("retry-after", "900".parse().unwrap());
        Reply::from(response)
    })
    .await;
    assert_eq!(
        outcome,
        Probed::Limited {
            failure: Failure::RateLimited,
            wait: Some(Duration::from_secs(7200)),
            retry_after: Some(Duration::from_secs(900)),
        }
    );
}

#[tokio::test]
async fn a_limit_inside_the_stream_is_a_refusal() {
    let outcome = probed(|| {
        Reply::from(sse(&format!(
            "{RESPONSE_CREATED}event: response.failed\ndata: {}\n\n",
            r#"{"type":"response.failed","response":{"error":{"code":"insufficient_quota"}}}"#
        )))
    })
    .await;
    assert_eq!(
        outcome,
        Probed::Limited {
            failure: Failure::Exhausted,
            wait: None,
            retry_after: None,
        }
    );
}

#[tokio::test]
async fn another_failure_says_nothing_of_the_limit() {
    let outcome = probed(|| Reply::from(reply(500, "broken"))).await;
    assert_eq!(outcome, Probed::Failed(Failure::ServerError));
    let unreachable = crate::Upstream::parse("http://127.0.0.1:0").unwrap();
    assert_eq!(
        probe(&unreachable, &kept()).await,
        Probed::Failed(Failure::Unreachable)
    );
}

#[tokio::test]
async fn a_probe_the_upstream_never_answers_gives_up() {
    let upstream = FakeUpstream::start(|_| Reply::Stall).await;
    let clock = Arc::new(clock::Manual::default());
    let probing = tokio::spawn({
        let (upstream, clock) = (upstream.url(""), clock.clone());
        async move { probe_with(&upstream, &kept(), clock).await }
    });
    upstream.received(1).await;
    clock.expire().await;
    assert_eq!(probing.await.unwrap(), Probed::Failed(Failure::Unreachable));
}
