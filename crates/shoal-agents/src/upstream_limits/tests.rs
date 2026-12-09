use super::*;
use crate::stand_in::Fixture;
use crate::time::UnixTime;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::executions::{
    AccountFingerprint, LimitKey, ServiceLimit, UpstreamAccount, UpstreamLimit,
};
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;

/// The key of a request for glm-5.3 through a gateway with its own key.
fn gateway_key() -> LimitKey {
    LimitKey {
        account: Some(UpstreamAccount {
            upstream: "https://gateway".into(),
            account: AccountFingerprint::of_digest("a1".into()),
        }),
        model: Some("glm-5.3".into()),
    }
}

#[tokio::test]
async fn a_reported_limit_stands_until_the_proxy_or_its_execution_ends() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("agent").await;
    let started = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            crate::executions::ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let execution = started.plan.id.clone();
    let selector = SpaceSelector::id(&workspace.id);
    let limit = UpstreamLimit {
        limit: ServiceLimit::RateLimited,
        until: Some(UnixTime::from_seconds(5_000)),
        retry_at: None,
        key: gateway_key(),
        api: None,
    };
    let limits = || {
        fixture
            .agents
            .upstream_limits()
            .lock()
            .unwrap()
            .of(&execution)
    };
    fixture
        .agents
        .report_upstream_limit(
            &*fixture.daemon,
            &selector,
            execution.clone(),
            Some(limit.clone()),
        )
        .await
        .unwrap();
    assert_eq!(limits().len(), 1);
    fixture
        .agents
        .report_upstream_limit(&*fixture.daemon, &selector, execution.clone(), None)
        .await
        .unwrap();
    assert!(limits().is_empty());

    fixture
        .agents
        .report_upstream_limit(&*fixture.daemon, &selector, execution.clone(), Some(limit))
        .await
        .unwrap();
    assert_eq!(limits().len(), 1);
    fixture
        .agents
        .finish_execution(
            &*fixture.daemon,
            execution.clone(),
            crate::executions::ExecutionKind::Command,
            Some(0),
        )
        .await
        .unwrap();
    assert!(limits().is_empty());
}

#[tokio::test]
async fn a_chats_agent_reports_its_limit_too() {
    let fixture = Fixture::new().await;
    let chat = fixture.chat("master").await;
    let limit = UpstreamLimit {
        limit: ServiceLimit::Exhausted,
        until: Some(UnixTime::from_seconds(5_000)),
        retry_at: None,
        key: gateway_key(),
        api: None,
    };
    let execution = ExecutionId::from("chat-agent");
    let selector = SpaceSelector::id(&chat);
    (fixture.agents)
        .report_upstream_limit(&*fixture.daemon, &selector, execution.clone(), Some(limit))
        .await
        .unwrap();
    let limits = fixture.agents.upstream_limits().lock().unwrap();
    assert_eq!(limits.of(&execution).len(), 1);
}

#[tokio::test]
async fn the_last_limit_of_an_execution_whose_record_is_gone_goes_at_the_next_report() {
    let fixture = Fixture::new().await;
    let chat = fixture.chat("master").await;
    let selector = SpaceSelector::id(&chat);
    let limit = UpstreamLimit {
        limit: ServiceLimit::RateLimited,
        until: Some(UnixTime::from_seconds(5_000)),
        retry_at: None,
        key: gateway_key(),
        api: None,
    };
    let gone = ExecutionId::from("gone");
    for execution in [gone.clone(), ExecutionId::from("other")] {
        (fixture.agents)
            .report_upstream_limit(&*fixture.daemon, &selector, execution, Some(limit.clone()))
            .await
            .unwrap();
    }
    let limits = fixture.agents.upstream_limits().lock().unwrap();
    assert_eq!(limits.last(&gone), None);
    assert!(limits.last(&ExecutionId::from("other")).is_some());
}
