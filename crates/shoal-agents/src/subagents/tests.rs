use super::*;
use crate::{model::Workspace, stand_in::Fixture, state::AgentState};

/// A workspace whose tracked agent is idle, and the execution it runs in.
async fn idle_agent(fixture: &Fixture) -> (Workspace, ExecutionId) {
    let workspace = fixture.workspace("idle").await;
    let id = fixture.execution(&workspace, "agent", None).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .set_agent_state(
            &*fixture.daemon,
            &space,
            AgentState::Idle,
            Some(id.clone()),
            None,
        )
        .await
        .unwrap();
    (workspace, id)
}

/// Report `change` to the subagents of `execution` in `workspace` at `at`.
async fn report(
    fixture: &Fixture,
    workspace: &Workspace,
    execution: &ExecutionId,
    change: SubagentChange,
    at: UnixTime,
) {
    let space = SpaceSelector::id(&workspace.id);
    (fixture.agents.report_subagent(
        &*fixture.daemon,
        &space,
        Some(execution.clone()),
        change,
        at,
    ))
    .await
    .unwrap();
}

/// The turn state protection reads for `execution`.
async fn state(fixture: &Fixture, execution: &ExecutionId) -> AgentState {
    fixture.agents.agent_turns().await.unwrap()[execution].state
}

fn started(agent_id: &str) -> SubagentChange {
    SubagentChange::Started {
        agent_id: agent_id.into(),
    }
}

fn stopped(agent_id: &str) -> SubagentChange {
    SubagentChange::Stopped {
        agent_id: agent_id.into(),
    }
}

#[tokio::test]
async fn an_idle_agent_works_while_one_of_its_subagents_runs() {
    let fixture = Fixture::new().await;
    let (workspace, id) = idle_agent(&fixture).await;
    let now = UnixTime::now();
    for agent_id in ["a1", "a2"] {
        report(&fixture, &workspace, &id, started(agent_id), now).await;
    }
    assert_eq!(state(&fixture, &id).await, AgentState::Working);

    report(&fixture, &workspace, &id, stopped("a1"), now).await;
    assert_eq!(state(&fixture, &id).await, AgentState::Working);
    report(&fixture, &workspace, &id, stopped("a2"), now).await;
    assert_eq!(state(&fixture, &id).await, AgentState::Idle);
}

#[tokio::test]
async fn a_subagent_whose_stop_is_lost_counts_until_its_requests_stop() {
    let fixture = Fixture::new().await;
    let (workspace, id) = idle_agent(&fixture).await;
    let long_ago = UnixTime::now() - LOST_AFTER - Duration::from_secs(60);
    report(&fixture, &workspace, &id, started("a1"), long_ago).await;
    assert_eq!(
        state(&fixture, &id).await,
        AgentState::Working,
        "without a proxy, it counts until its stop"
    );

    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .report_subagent_request(&*fixture.daemon, &space, id.clone(), long_ago))
    .await
    .unwrap();
    assert_eq!(state(&fixture, &id).await, AgentState::Idle);

    (fixture
        .agents
        .report_subagent_request(&*fixture.daemon, &space, id.clone(), UnixTime::now()))
    .await
    .unwrap();
    assert_eq!(state(&fixture, &id).await, AgentState::Working);
}

#[tokio::test]
async fn a_session_start_ends_the_subagents_of_the_session_before() {
    let fixture = Fixture::new().await;
    let (workspace, id) = idle_agent(&fixture).await;
    let now = UnixTime::now();
    report(&fixture, &workspace, &id, started("a1"), now).await;
    report(
        &fixture,
        &workspace,
        &id,
        SubagentChange::SessionStarted,
        now,
    )
    .await;
    assert_eq!(state(&fixture, &id).await, AgentState::Idle);
}

#[tokio::test]
async fn a_stop_that_arrives_before_its_start_leaves_the_subagent_stopped() {
    let fixture = Fixture::new().await;
    let (workspace, id) = idle_agent(&fixture).await;
    let now = UnixTime::now();
    report(&fixture, &workspace, &id, stopped("a1"), now).await;
    report(&fixture, &workspace, &id, started("a1"), now).await;
    assert_eq!(state(&fixture, &id).await, AgentState::Idle);
}

#[tokio::test]
async fn a_resumed_subagent_runs_again_until_its_next_stop() {
    let fixture = Fixture::new().await;
    let (workspace, id) = idle_agent(&fixture).await;
    let now = UnixTime::now();
    for change in [started("a1"), stopped("a1"), started("a1")] {
        report(&fixture, &workspace, &id, change, now).await;
    }
    assert_eq!(state(&fixture, &id).await, AgentState::Working);
    report(&fixture, &workspace, &id, stopped("a1"), now).await;
    assert_eq!(state(&fixture, &id).await, AgentState::Idle);
}

#[tokio::test]
async fn a_session_start_forgets_the_requests_its_proxy_passed_before() {
    let fixture = Fixture::new().await;
    let (workspace, id) = idle_agent(&fixture).await;
    let long_ago = UnixTime::now() - LOST_AFTER - Duration::from_secs(60);
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .report_subagent_request(&*fixture.daemon, &space, id.clone(), long_ago))
    .await
    .unwrap();
    // A restore in place started the session without the proxy.
    report(
        &fixture,
        &workspace,
        &id,
        SubagentChange::SessionStarted,
        long_ago,
    )
    .await;
    report(&fixture, &workspace, &id, started("a1"), long_ago).await;
    assert_eq!(state(&fixture, &id).await, AgentState::Working);
}

fn subagent(started_at: i64, starts: u32, stops: u32) -> StoredSubagent {
    StoredSubagent {
        starts,
        stops,
        ..StoredSubagent::unseen(&"agent".into(), "sub", UnixTime::from_seconds(started_at))
    }
}

/// A start counts one more and keeps the latest start, and a stop counts
/// one more, whichever arrives first.
#[test]
fn starts_and_stops_count_whichever_arrives_first() {
    let at = |seconds| UnixTime::from_seconds(seconds);
    let (start, stop) = (started("sub"), stopped("sub"));
    let first_stop = counted(
        StoredSubagent::unseen(&"agent".into(), "sub", at(10)),
        &stop,
        at(10),
    );
    assert_eq!((first_stop.starts, first_stop.stops), (0, 1));
    let then_started = counted(first_stop, &start, at(20));
    assert_eq!(
        (
            then_started.started_at,
            then_started.starts,
            then_started.stops
        ),
        (at(20), 1, 1)
    );
    let late_report = counted(subagent(30, 1, 0), &start, at(25));
    assert_eq!((late_report.started_at, late_report.starts), (at(30), 2));
}

/// A subagent that started more often than it stopped counts until no
/// start or request of its agent's subagents passed after `since`, and
/// without any request through the proxy until it stops.
#[test]
fn a_running_subagent_counts_until_its_starts_and_requests_are_older_than_since() {
    let since = UnixTime::from_seconds(100);
    let request = |seconds| Some(UnixTime::from_seconds(seconds));
    assert!(subagent(50, 1, 0).counts(None, since));
    assert!(subagent(50, 1, 0).counts(request(101), since));
    assert!(subagent(101, 1, 0).counts(request(50), since));
    assert!(!subagent(50, 1, 0).counts(request(100), since));
    assert!(!subagent(200, 1, 1).counts(None, since));
    assert!(!subagent(200, 2, 1).stopped().counts(None, since));
}
