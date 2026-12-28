use shoal_protocol::{space_names::SpaceSelector, state::AgentState};

use super::*;
use crate::{
    model::Workspace,
    stand_in::{Fixture, background_command},
};

const START: UnixTime = UnixTime::from_seconds(1_800_000_000);

/// A workspace whose agent, which a restart can resume, idles with updates
/// waiting.
async fn idle_with_updates(fixture: &Fixture) -> Workspace {
    idle_with_updates_as(fixture, "codex", true).await
}

async fn idle_with_updates_as(fixture: &Fixture, name: &str, resumable: bool) -> Workspace {
    let (workspace, _) = fixture.idle_agent(name, resumable).await;
    (fixture.recorded.updated.lock().unwrap()).push(workspace.id.clone());
    workspace
}

async fn report(fixture: &Fixture, workspace: &Workspace, state: AgentState) {
    let selector = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &selector, state, None, None)
        .await
        .unwrap();
}

async fn fail(fixture: &Fixture, workspace: &Workspace, error: &str) {
    let selector = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .note_failed_wake(&*fixture.daemon, &selector, error)
        .await
        .unwrap();
}

/// The errors of the failed wakes the log of the space `id` keeps.
pub(crate) async fn logged(fixture: &Fixture, id: &SpaceId) -> Vec<String> {
    let id = id.clone();
    let events = (fixture.agents.store)
        .read(move |db| shoal_store::test_support::journal::space_events(db, &id))
        .await
        .unwrap();
    (events.into_iter())
        .filter(|details| matches!(details.event, SpaceEvent::WakeFailed))
        .filter_map(|details| details.error)
        .collect()
}

/// Sweeps at `at` and returns every alert the user has.
async fn sweep(fixture: &Fixture, waiting: &mut Waiting, at: UnixTime) -> Vec<String> {
    (fixture.agents)
        .tell_failed_wakes(&*fixture.daemon, waiting, at)
        .await;
    (fixture.user_alerts().into_iter())
        .map(|(.., message)| message)
        .collect()
}

#[tokio::test]
async fn updates_that_outlast_a_failed_wake_alert_once() {
    let fixture = Fixture::new().await;
    let workspace = idle_with_updates(&fixture).await;
    let mut waiting = Waiting::default();
    assert!(
        sweep(&fixture, &mut waiting, START + GRACE * 2)
            .await
            .is_empty()
    );

    fail(&fixture, &workspace, "terminal\nunavailable").await;
    let start = START + GRACE * 3;
    assert!(sweep(&fixture, &mut waiting, start).await.is_empty());
    let alerts = sweep(&fixture, &mut waiting, start + GRACE).await;
    let [alert] = alerts.as_slice() else {
        panic!("{alerts:?}")
    };
    assert!(alert.contains("terminal unavailable"), "{alert}");

    fail(&fixture, &workspace, "terminal still unavailable").await;
    let later = start + GRACE * 4;
    assert_eq!(sweep(&fixture, &mut waiting, later).await.len(), 1);
}

#[tokio::test]
async fn the_log_keeps_the_first_failure_of_an_idle_stretch() {
    let fixture = Fixture::new().await;
    let workspace = idle_with_updates(&fixture).await;
    for error in ["busy", "still busy"] {
        fail(&fixture, &workspace, error).await;
    }
    assert_eq!(logged(&fixture, &workspace.id).await, ["busy"]);
}

#[tokio::test]
async fn a_failed_wake_ends_with_the_turn_it_waited_in() {
    let fixture = Fixture::new().await;
    let workspace = idle_with_updates(&fixture).await;
    let mut waiting = Waiting::default();
    fail(&fixture, &workspace, "busy").await;
    sweep(&fixture, &mut waiting, START).await;
    report(&fixture, &workspace, AgentState::Working).await;
    report(&fixture, &workspace, AgentState::Idle).await;
    let late = START + GRACE * 2;
    assert!(sweep(&fixture, &mut waiting, late).await.is_empty());
}

#[tokio::test]
async fn updates_that_arrive_long_after_a_failed_wake_get_the_whole_grace() {
    let fixture = Fixture::new().await;
    let workspace = idle_with_updates(&fixture).await;
    let mut waiting = Waiting::default();
    fail(&fixture, &workspace, "incomplete protocol frame").await;
    sweep(&fixture, &mut waiting, START).await;
    fixture.recorded.updated.lock().unwrap().clear();
    let later = START + GRACE * 2;
    assert!(sweep(&fixture, &mut waiting, later).await.is_empty());

    (fixture.recorded.updated.lock().unwrap()).push(workspace.id.clone());
    assert!(sweep(&fixture, &mut waiting, later).await.is_empty());
    let alerts = sweep(&fixture, &mut waiting, later + GRACE).await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
}

#[tokio::test]
async fn the_alert_names_the_command_that_recovers_the_agent() {
    let agents = [
        ("codex", true, vec!["shoal restart"]),
        ("opencode", false, vec!["shoal stop", "shoal resume"]),
        ("codex", false, vec!["shoal attach"]),
    ];
    for (name, resumable, commands) in agents {
        let fixture = Fixture::new().await;
        let workspace = idle_with_updates_as(&fixture, name, resumable).await;
        let mut waiting = Waiting::default();
        fail(&fixture, &workspace, "busy").await;
        sweep(&fixture, &mut waiting, START).await;
        let alerts = sweep(&fixture, &mut waiting, START + GRACE).await;
        let shown = fixture.agents.shown_space(&workspace.id);
        for command in commands {
            let command = format!("`{command} {shown}`");
            assert!(alerts[0].contains(&command), "{name}: {alerts:?}");
        }
        assert!(!alerts[0].contains("stops the work"), "{name}: {alerts:?}");
    }
}

#[tokio::test]
async fn the_alert_tells_of_background_work_its_command_stops() {
    let fixture = Fixture::new().await;
    let (workspace, execution) = fixture.idle_agent("codex", true).await;
    (fixture.recorded.updated.lock().unwrap()).push(workspace.id.clone());
    let mut command = background_command(&execution.plan.id);
    let mut waiting = Waiting::default();
    fail(&fixture, &workspace, "busy").await;
    sweep(&fixture, &mut waiting, START).await;
    let alerts = sweep(&fixture, &mut waiting, START + GRACE).await;
    command.kill().await.unwrap();
    command.wait().await.unwrap();
    assert!(alerts[0].contains("stops the work"), "{alerts:?}");
}

#[tokio::test]
async fn an_agent_the_user_may_type_to_raises_no_alert() {
    let fixture = Fixture::new().await;
    let workspace = idle_with_updates(&fixture).await;
    let mut waiting = Waiting::default();
    fail(&fixture, &workspace, "incomplete protocol frame").await;
    (fixture.agents)
        .record_interaction(&workspace.id, UnixTime::now())
        .await
        .unwrap();
    sweep(&fixture, &mut waiting, START).await;
    let late = START + GRACE * 2;
    assert!(sweep(&fixture, &mut waiting, late).await.is_empty());
}
