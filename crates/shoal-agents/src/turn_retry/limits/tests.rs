use shoal_protocol::agent::Agent;
use shoal_protocol::executions::{
    AccountFingerprint, LimitKey, ServiceLimit, UpstreamAccount, UpstreamLimit,
};
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::state::TurnFailure;
use crate::upstream_limits::standing::{Met, Route};

const LIMITED: TurnFailure = TurnFailure::RateLimited;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn keyed(model: &str) -> Key {
    Key {
        route: Route::Account(UpstreamAccount {
            upstream: "https://gateway.example".into(),
            account: AccountFingerprint::of_digest("5e8b".into()),
        }),
        model: Some(model.into()),
    }
}

fn own_login(model: &str) -> Key {
    Key {
        route: Route::Tool(Agent::from("claude")),
        model: Some(model.into()),
    }
}

fn met(until: i64) -> Met {
    Met {
        limit: ServiceLimit::RateLimited,
        until: at(until),
        api: None,
    }
}

fn waited_key(key: &Key) -> WaitedKey {
    WaitedKey::of(key).unwrap()
}

/// A pending retry of `execution`'s turn, due at 100, waiting for `limit`.
fn pending(execution: &str, limit: Option<WaitedKey>) -> Recorded {
    Recorded {
        space: "work".into(),
        execution: execution.into(),
        delivered: false,
        retry: StoredRetry {
            failure: TurnFailure::RateLimited,
            attempt: 1,
            due_at: at(100),
            resets_at: None,
            limit,
        },
    }
}

/// A retry waits for the limit of the key its execution's proxy last met,
/// while that stands, until the longest of its limits ends.
#[test]
fn a_retry_waits_for_the_standing_limit_its_proxy_last_met() {
    let mut limits = Limits::default();
    let execution = ExecutionId::from("agent");
    assert_eq!(waited(&limits, &execution, LIMITED, at(0)), None);
    limits.keep(&execution, None, keyed("haiku"), met(500), UnixTime::EPOCH);
    limits.keep(&execution, None, keyed("opus"), met(1_000), UnixTime::EPOCH);
    limits.keep(
        &"other".into(),
        None,
        keyed("opus"),
        met(2_000),
        UnixTime::EPOCH,
    );
    let expected = Waited {
        key: waited_key(&keyed("opus")),
        until: at(2_000),
    };
    assert_eq!(waited(&limits, &execution, LIMITED, at(0)), Some(expected));
    assert_eq!(waited(&limits, &execution, LIMITED, at(2_000)), None);
}

/// A turn that a limit did not end, such as a server error while a limit
/// of the key its proxy last met stands, waits for no key.
#[test]
fn a_failure_no_limit_caused_waits_for_no_key() {
    let mut limits = Limits::default();
    let execution = ExecutionId::from("agent");
    limits.keep(
        &execution,
        None,
        keyed("haiku"),
        met(1_000),
        UnixTime::EPOCH,
    );
    for failure in [
        TurnFailure::ServerError,
        TurnFailure::Overloaded,
        TurnFailure::Other,
    ] {
        assert_eq!(waited(&limits, &execution, failure, at(0)), None);
    }
}

/// A limit of an agent's own login names no key a lift reaches, so its
/// turns wait for no key.
#[test]
fn a_limit_of_an_agents_own_login_holds_no_retry() {
    let mut limits = Limits::default();
    let execution = ExecutionId::from("agent");
    limits.keep(
        &execution,
        None,
        own_login("opus"),
        met(1_000),
        UnixTime::EPOCH,
    );
    assert_eq!(waited(&limits, &execution, LIMITED, at(0)), None);
}

/// A retry that waits for a key is due a margin past the limit's end,
/// whatever its backoff said.
#[test]
fn a_retry_waiting_for_a_key_is_due_past_its_end() {
    let waited = Waited {
        key: waited_key(&keyed("opus")),
        until: at(1_000),
    };
    let retry = pending("agent", None).retry.waiting_for(waited.clone());
    assert_eq!(
        (retry.due_at, retry.limit),
        (at(1_000) + RESET_MARGIN, Some(waited.key))
    );
}

/// A limit of its key holds a retry past the limit's end, and so does the
/// limit its own execution's proxy met after a limit's failure was
/// recorded, which gives it the key. It holds no retry of another key or
/// execution, nor one of a failure no limit caused.
#[test]
fn a_limit_holds_the_retries_of_its_key_and_of_its_execution() {
    let (opus, haiku) = (waited_key(&keyed("opus")), waited_key(&keyed("haiku")));
    let agent = ExecutionId::from("agent");
    let held_until = |recorded: &Recorded| {
        held(recorded, &agent, &opus, at(1_000)).map(|retry| (retry.due_at, retry.limit))
    };
    let past = Some((at(1_000) + RESET_MARGIN, Some(opus.clone())));
    assert_eq!(held_until(&pending("other", Some(opus.clone()))), past);
    assert_eq!(held_until(&pending("agent", None)), past);
    assert_eq!(held_until(&pending("other", None)), None);
    let mut server_error = pending("agent", None);
    server_error.retry.failure = TurnFailure::ServerError;
    assert_eq!(held_until(&server_error), None);
    assert_eq!(held_until(&pending("agent", Some(haiku))), None);
    let mut later = pending("other", Some(opus.clone()));
    later.retry.due_at = at(5_000);
    assert_eq!(held_until(&later), Some((at(5_000), Some(opus))));
}

/// A lift of its key makes a retry due at once, and keeps an earlier due
/// time; it leaves the retries of another key and those of none.
#[test]
fn a_lift_makes_the_retries_of_its_key_due() {
    let (opus, haiku) = (waited_key(&keyed("opus")), waited_key(&keyed("haiku")));
    let due_at = |recorded: &Recorded, now| lifted(recorded, &opus, now).map(|retry| retry.due_at);
    let waiting = pending("agent", Some(opus.clone()));
    assert_eq!(due_at(&waiting, at(40)), Some(at(40)));
    assert_eq!(due_at(&waiting, at(400)), Some(at(100)));
    assert_eq!(due_at(&pending("agent", Some(haiku)), at(40)), None);
    assert_eq!(due_at(&pending("agent", None), at(40)), None);
}

/// The key a proxy with its own upstream and key reports for `model`.
fn gateway(model: &str) -> LimitKey {
    keyed(model).limit_key().unwrap()
}

/// Two workspaces whose `claude` agents run in the returned executions.
async fn two_agents() -> (
    crate::stand_in::Fixture,
    [(crate::model::Workspace, ExecutionId); 2],
) {
    let fixture = crate::stand_in::Fixture::with_config("").await;
    let mut agents = Vec::new();
    for name in ["limited", "other"] {
        let workspace = fixture.workspace(name).await;
        let claude = Some(Agent::from("claude"));
        let execution = fixture.execution(&workspace, name, claude).await;
        agents.push((workspace, execution));
    }
    (fixture, agents.try_into().unwrap())
}

fn selector(workspace: &crate::model::Workspace) -> SpaceSelector {
    SpaceSelector::id(&workspace.id)
}

/// Report that `execution`'s proxy met a rate limit of opus at the
/// gateway until `until`.
async fn limit(
    fixture: &crate::stand_in::Fixture,
    (workspace, execution): &(crate::model::Workspace, ExecutionId),
    until: UnixTime,
) {
    let limit = UpstreamLimit {
        limit: ServiceLimit::RateLimited,
        until: Some(until),
        retry_at: None,
        key: gateway("opus"),
        api: None,
    };
    (fixture.agents)
        .report_upstream_limit(
            &*fixture.daemon,
            &selector(workspace),
            execution.clone(),
            Some(limit),
        )
        .await
        .unwrap();
}

/// Report that the agent of `execution`'s turn ended on a rate limit.
async fn fail(
    fixture: &crate::stand_in::Fixture,
    (workspace, execution): &(crate::model::Workspace, ExecutionId),
) {
    (fixture.agents)
        .report_turn_failure(
            &*fixture.daemon,
            &selector(workspace),
            TurnFailure::RateLimited.into(),
            Some(execution.clone()),
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
}

/// Report that the upstream answered a request of `key` from `execution`'s
/// proxy.
async fn answered(
    fixture: &crate::stand_in::Fixture,
    (workspace, execution): &(crate::model::Workspace, ExecutionId),
    key: LimitKey,
) {
    (fixture.agents)
        .report_upstream_answered(
            &*fixture.daemon,
            &selector(workspace),
            execution.clone(),
            key,
        )
        .await
        .unwrap();
}

/// When the pending retry of `workspace`'s agent is due.
async fn due_at(
    fixture: &crate::stand_in::Fixture,
    workspace: &crate::model::Workspace,
) -> UnixTime {
    let space = workspace.id.clone();
    let retry = (fixture.agents.store)
        .read(move |db| super::super::get(db, &space))
        .await
        .unwrap();
    retry.unwrap().due_at
}

/// Deliver the retries due now, and the messages the limited agent got.
async fn delivered(
    fixture: &crate::stand_in::Fixture,
    workspace: &crate::model::Workspace,
) -> Vec<String> {
    fixture
        .agents
        .deliver_turn_retries(UnixTime::now())
        .await
        .unwrap();
    (fixture.agents)
        .agent_messages(&*fixture.daemon, &selector(workspace))
        .await
        .unwrap()
        .into_iter()
        .map(|message| message.message)
        .collect()
}

/// A turn a limit of its key ended waits for that key, not its backoff,
/// and continues once when another agent's answer of the key lifts it
/// before its end; an answer of another model leaves it waiting.
#[tokio::test]
async fn a_limited_turn_continues_once_when_its_key_lifts() {
    let (fixture, [limited, other]) = two_agents().await;
    let until = UnixTime::now() + std::time::Duration::from_secs(5 * 60 * 60);
    limit(&fixture, &limited, until).await;
    fail(&fixture, &limited).await;
    assert_eq!(due_at(&fixture, &limited.0).await, until + RESET_MARGIN);
    assert!(fixture.agents.wakes_held(&limited.0.id).await.unwrap());
    answered(&fixture, &other, gateway("haiku")).await;
    assert_eq!(delivered(&fixture, &limited.0).await, Vec::<String>::new());
    answered(&fixture, &other, gateway("opus")).await;
    let continued = super::super::continuation(TurnFailure::RateLimited, 1);
    assert_eq!(delivered(&fixture, &limited.0).await, [continued]);
}

/// A failure reported before its proxy's limit waits for the limit's key
/// once the limit arrives.
#[tokio::test]
async fn a_failure_before_its_limit_waits_for_the_limits_key() {
    let (fixture, [limited, other]) = two_agents().await;
    fail(&fixture, &limited).await;
    let until = UnixTime::now() + std::time::Duration::from_secs(5 * 60 * 60);
    limit(&fixture, &limited, until).await;
    assert!(fixture.agents.wakes_held(&limited.0.id).await.unwrap());
    assert_eq!(delivered(&fixture, &limited.0).await, Vec::<String>::new());
    assert_eq!(due_at(&fixture, &limited.0).await, until + RESET_MARGIN);
    answered(&fixture, &other, gateway("opus")).await;
    assert_eq!(delivered(&fixture, &limited.0).await.len(), 1);
}
