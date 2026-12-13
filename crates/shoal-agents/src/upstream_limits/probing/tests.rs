use shoal_protocol::executions::{AccountFingerprint, UpstreamAccount};

use super::*;
use crate::stand_in::Fixture;
use crate::upstream_limits::standing::Key;
use shoal_ids::execution_ids::ExecutionId;

fn chosen() -> Chosen {
    Chosen {
        key: Key {
            route: Route::Account(UpstreamAccount {
                upstream: "https://gateway".into(),
                account: AccountFingerprint::of_digest("a1".into()),
            }),
            model: Some("glm-5.3".into()),
        },
        execution: ExecutionId::from("held"),
        proxy_key: shoal_core::value::Value::Written("key".into()),
    }
}

/// A fixture whose execution `held` met the limit of [`chosen`]'s key,
/// standing an hour from `now`, and whose proxy kept a request of it.
async fn limited(now: UnixTime) -> Fixture {
    let fixture = Fixture::new().await;
    let Chosen { key, execution, .. } = chosen();
    let met = Met {
        limit: ServiceLimit::RateLimited,
        until: now + Duration::from_secs(3600),
        api: None,
    };
    {
        let mut limits = fixture.agents.upstream_limits().lock().unwrap();
        limits.keep(&execution, None, key.clone(), met, now);
        limits.refused(&key, now, None);
    }
    let request = serde_json::from_value(serde_json::json!({
        "method": "POST",
        "path_and_query": "/v1/messages",
        "headers": [],
        "body": "{}",
    }))
    .unwrap();
    let dir = fixture.agents.paths.refused_requests();
    refused::keep(&dir, &execution, &key.limit_key().unwrap(), &request).unwrap();
    fixture
}

fn kept(fixture: &Fixture) -> bool {
    let Chosen { key, execution, .. } = chosen();
    let dir = fixture.agents.paths.refused_requests();
    refused::kept(&dir, &execution, &key.limit_key().unwrap())
}

#[tokio::test]
async fn an_answered_probe_lifts_the_limit_and_forgets_its_requests() {
    let now = UnixTime::now();
    let fixture = limited(now).await;
    fixture
        .agents
        .probed(&*fixture.daemon, &chosen(), Probed::Answered, now)
        .await;
    let limits = fixture.agents.upstream_limits().lock().unwrap();
    assert!(limits.standing(now).is_empty());
    assert!(!kept(&fixture), "the request outlived its limit");
}

#[tokio::test]
async fn a_refused_probe_keeps_the_limit_until_the_end_it_names() {
    let now = UnixTime::now();
    let fixture = limited(now).await;
    let refused = Probed::Limited {
        failure: shoal_proxy::Failure::RateLimited,
        wait: Some(Duration::from_secs(7200)),
        retry_after: Some(Duration::from_secs(1200)),
    };
    let later = now + Duration::from_secs(600);
    fixture
        .agents
        .probed(&*fixture.daemon, &chosen(), refused, later)
        .await;
    let limits = fixture.agents.upstream_limits().lock().unwrap();
    let standing = limits.standing(later);
    let until = standing
        .get(&chosen().key)
        .map(|standing| standing.met.until);
    assert_eq!(until, Some(later + Duration::from_secs(7200)));
    let attempts = limits.attempts(&chosen().key).copied().unwrap();
    assert_eq!(attempts.retry_at, Some(later + Duration::from_secs(1200)));
    assert!(kept(&fixture), "the request went while its limit stands");
}

#[tokio::test]
async fn another_failure_leaves_the_limit_as_it_was() {
    let now = UnixTime::now();
    let fixture = limited(now).await;
    let failed = Probed::Failed(shoal_proxy::Failure::ServerError);
    fixture
        .agents
        .probed(&*fixture.daemon, &chosen(), failed, now)
        .await;
    let limits = fixture.agents.upstream_limits().lock().unwrap();
    let until = (limits.standing(now).get(&chosen().key)).map(|standing| standing.met.until);
    assert_eq!(until, Some(now + Duration::from_secs(3600)));
    assert!(kept(&fixture), "the request went while its limit stands");
}
