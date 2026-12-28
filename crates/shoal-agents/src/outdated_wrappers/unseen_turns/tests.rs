use super::*;
use crate::{executions::StartedExecution, protocol::VERSION, stand_in::Fixture};

const START: UnixTime = UnixTime::from_seconds(1_800_000_000);

/// A space with updates waiting, whose agent `name` last reported `state` under
/// a wrapper that speaks `protocol`. The agent runs while its execution is kept.
async fn agent(
    fixture: &Fixture,
    name: &str,
    state: AgentState,
    protocol: u32,
) -> (SpaceId, StartedExecution) {
    let (workspace, execution) = fixture.idle_agent(name, false).await;
    let run = execution.plan.id.clone();
    fixture.agents.note_wrapper_protocol(&run, protocol).await;
    report(fixture, &workspace.id, state, run).await;
    (fixture.recorded.updated.lock().unwrap()).push(workspace.id.clone());
    (workspace.id, execution)
}

async fn report(fixture: &Fixture, id: &SpaceId, state: AgentState, run: ExecutionId) {
    (fixture.agents)
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(id),
            state,
            Some(run),
            None,
        )
        .await
        .unwrap();
}

/// Sweeps at `at` and returns every alert the user has.
async fn sweep(fixture: &Fixture, unseen: &mut UnseenTurns, at: UnixTime) -> Vec<String> {
    (fixture.agents)
        .tell_unseen_turns(&*fixture.daemon, unseen, at)
        .await;
    (fixture.user_alerts().into_iter())
        .map(|(.., message)| message)
        .collect()
}

#[tokio::test]
async fn updates_that_outwait_an_unseen_turn_alert_once() {
    for state in [AgentState::Working, AgentState::Waiting] {
        let fixture = Fixture::new().await;
        let (id, _execution) = agent(&fixture, "opencode", state, VERSION - 1).await;
        let mut unseen = UnseenTurns::default();
        assert!(sweep(&fixture, &mut unseen, START).await.is_empty());
        for after in [GRACE, GRACE * 3] {
            let alerts = sweep(&fixture, &mut unseen, START + after).await;
            let [alert] = alerts.as_slice() else {
                panic!("{state:?}: {alerts:?}")
            };
            let shown = fixture.agents.shown_space(&id);
            assert!(alert.contains(&format!("`shoal stop {shown}`")), "{alert}");
            assert!(alert.contains("stops the work"), "{alert}");
        }
    }
}

/// A hook runs the installed release, so it reports the turns of its agent
/// whatever release the wrapper is of.
#[tokio::test]
async fn only_a_turn_the_daemon_may_not_see_end_alerts() {
    for (name, state, protocol) in [
        ("opencode", AgentState::Working, VERSION),
        ("opencode", AgentState::Idle, VERSION - 1),
        ("claude", AgentState::Working, VERSION - 1),
    ] {
        let fixture = Fixture::new().await;
        let _agent = agent(&fixture, name, state, protocol).await;
        let mut unseen = UnseenTurns::default();
        sweep(&fixture, &mut unseen, START).await;
        let alerts = sweep(&fixture, &mut unseen, START + GRACE).await;
        assert!(alerts.is_empty(), "{name} {state:?}: {alerts:?}");
    }
}

#[tokio::test]
async fn updates_that_arrive_late_in_an_unseen_turn_get_the_whole_grace() {
    let fixture = Fixture::new().await;
    let (id, _execution) = agent(&fixture, "opencode", AgentState::Working, VERSION - 1).await;
    let mut unseen = UnseenTurns::default();
    sweep(&fixture, &mut unseen, START).await;
    fixture.recorded.updated.lock().unwrap().clear();
    let later = START + GRACE * 2;
    sweep(&fixture, &mut unseen, later).await;
    fixture.recorded.updated.lock().unwrap().push(id);
    assert!(sweep(&fixture, &mut unseen, later).await.is_empty());
    let alerts = sweep(&fixture, &mut unseen, later + GRACE).await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
}
