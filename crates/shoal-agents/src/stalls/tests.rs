use super::*;
use crate::{model::Workspace, stand_in::Fixture, state::Sleep};
use shoal_protocol::{agent_ends::EndCause, alerts::AlertKind, space_names::SpaceSelector};
use std::time::Duration;

const LATER: Duration = Duration::from_secs(600);

async fn idle(fixture: &Fixture, name: &str) -> Workspace {
    let workspace = fixture.workspace(name).await;
    report(fixture, &workspace, AgentState::Idle).await;
    workspace
}

async fn report(fixture: &Fixture, workspace: &Workspace, state: AgentState) {
    let selector = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &selector, state, None, None)
        .await
        .unwrap();
}

async fn stalled(fixture: &Fixture, workspace: &Workspace) -> Option<Stalled> {
    let before = UnixTime::now() + LATER;
    (fixture.agents)
        .stalled_agent(&*fixture.daemon, &workspace.id, before)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_agent_stalls_once_it_has_been_idle_long_enough() {
    let fixture = Fixture::new().await;
    let workspace = idle(&fixture, "idle").await;
    let first = stalled(&fixture, &workspace).await.unwrap();
    assert!(!first.asleep);
    let too_early = UnixTime::now() - LATER;
    let early = (fixture.agents)
        .stalled_agent(&*fixture.daemon, &workspace.id, too_early)
        .await;
    assert_eq!(early.unwrap(), None);

    report(&fixture, &workspace, AgentState::Working).await;
    assert_eq!(stalled(&fixture, &workspace).await, None);
    report(&fixture, &workspace, AgentState::Idle).await;
    let second = stalled(&fixture, &workspace).await.unwrap();
    assert_ne!(first.turn, second.turn);
}

#[tokio::test]
async fn an_agent_that_never_ran_does_not_stall() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("new").await;
    assert_eq!(stalled(&fixture, &workspace).await, None);
}

#[tokio::test]
async fn an_agent_with_something_to_wait_for_does_not_stall() {
    let fixture = Fixture::new().await;
    let asked = idle(&fixture, "asked").await;
    (fixture.recorded.asked_threads.lock().unwrap()).insert(asked.id.clone());
    let requested = idle(&fixture, "requested").await;
    (fixture.recorded.pending_requests.lock().unwrap()).insert(requested.id.clone());
    let alerted = idle(&fixture, "alerted").await;
    (fixture.agents)
        .queue_agent_message(
            &*fixture.daemon,
            &alerted.id,
            AlertKind::ReviewRequested,
            "Review this".into(),
        )
        .await
        .unwrap();
    let running = idle(&fixture, "running").await;
    let id = running.id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            crate::handed_runs::tests::record_kept_run(tx, &id);
            Ok(())
        })
        .await
        .unwrap();
    for waiting in [&asked, &requested, &alerted, &running] {
        assert_eq!(stalled(&fixture, waiting).await, None, "{}", waiting.name);
    }
}

/// Neither a PR's activity nor a fix of its findings continues a review.
#[tokio::test]
async fn an_agent_that_only_follows_a_pr_or_its_findings_stalls() {
    let fixture = Fixture::new().await;
    let workspace = idle(&fixture, "follows").await;
    (fixture.recorded.open_prs.lock().unwrap()).insert(workspace.id.clone());
    (fixture.recorded.waiting_threads.lock().unwrap()).insert(workspace.id.clone());
    assert!(stalled(&fixture, &workspace).await.is_some());
}

#[tokio::test]
async fn a_manual_sleep_keeps_an_agent_from_stalling_and_another_does_not() {
    let fixture = Fixture::new().await;
    for (sleep, stalls) in [(Sleep::Permanent, true), (Sleep::Manual, false)] {
        let workspace = idle(&fixture, sleep.as_str()).await;
        let selector = SpaceSelector::id(&workspace.id);
        (fixture.agents)
            .sleep(&*fixture.daemon, &selector, Some(sleep), None)
            .await
            .unwrap();
        assert_eq!(stalled(&fixture, &workspace).await.is_some(), stalls);
    }
}

#[test]
fn an_agent_asleep_between_turns_stalls_and_one_stopped_mid_turn_does_not() {
    use crate::queue::asleep::tests::saved_asleep;
    let migrations = crate::migrations::TESTED;
    let mut db = shoal_store::test_support::migrated_with(migrations).unwrap();
    let tx = shoal_store::test_support::write_with(&mut db, migrations).unwrap();
    let before = UnixTime::now() + LATER;
    for (name, turn, stalls) in [
        ("idle", AgentState::Idle, true),
        ("mid-turn", AgentState::Working, false),
    ] {
        let id = SpaceId::from(name);
        saved_asleep(&tx, &id, EndCause::IdleSleep, turn);
        let stalled = idle_since(&tx.state(), &id, before).unwrap();
        assert_eq!(
            stalled.map(|stalled| stalled.asleep),
            stalls.then_some(true)
        );
    }
}
