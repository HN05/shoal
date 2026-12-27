use std::time::Duration;

use super::*;
use crate::executions::StartedExecution;
use crate::queue::state::{Measured, MeasuredKind, OneShotAdmission, Serving};
use crate::stand_in::Fixture;
use crate::state::{AgentState, Sleep};
use shoal_protocol::runs::{CommandKey, Estimate, EstimateSource, ExpectedDuration};
use shoal_protocol::space_names::SpaceSelector;

/// A time once the wait of an agent the user is not engaged with has
/// passed, whose wait is seconds.
fn later() -> UnixTime {
    UnixTime::now() + Duration::from_secs(60)
}

/// An idle chat whose agent runs in `mode`, in the fixture's repository
/// with a heavy chat mode `pair`, and its agent's execution.
async fn idle_chat(fixture: &Fixture, mode: &str) -> (SpaceId, StartedExecution) {
    let repo = fixture.repository().await;
    fixture.configure_repository(&repo.id, "[modes.pair]\nworktree = false\n");
    let (chat, execution) = fixture.chat_agent("talk", mode, &repo).await;
    let selector = SpaceSelector::id(&chat);
    let id = Some(execution.plan.id.clone());
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &selector, AgentState::Idle, id, None)
        .await
        .unwrap();
    (chat, execution)
}

/// A heavy chat's idle agent sleeps as a workspace's does.
#[tokio::test]
async fn a_heavy_chats_idle_agent_sleeps() {
    let fixture = Fixture::new().await;
    let (_, execution) = idle_chat(&fixture, "pair").await;

    (fixture.agents.stop_idle_agents(&*fixture.daemon, later()))
        .await
        .unwrap();

    assert!(*execution.stop.borrow());
}

/// A light chat's idle agent keeps running.
#[tokio::test]
async fn a_light_chats_idle_agent_keeps_running() {
    let fixture = Fixture::new().await;
    let (_, execution) = idle_chat(&fixture, "chat").await;

    (fixture.agents.stop_idle_agents(&*fixture.daemon, later()))
        .await
        .unwrap();

    assert!(!*execution.stop.borrow());
}

/// A `shoal run` command of the space `space`, admitted now and expected to
/// take `runs_for`.
fn running_command<'a>(
    fixture: &'a Fixture,
    space: &SpaceId,
    runs_for: Duration,
) -> OneShotAdmission<'a> {
    let duration = ExpectedDuration {
        seconds: runs_for.as_secs(),
        margin: 0,
        source: EstimateSource::Own,
        errors: EstimateSource::Own,
    };
    let estimate = Estimate {
        memory: 1 << 30,
        source: EstimateSource::Own,
        margin: None,
        duration: Some(duration),
    };
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("test".into())),
        estimate: Some(estimate),
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let serving = Serving {
        space: space.clone(),
        queued_after: 0,
    };
    let repository = "repo".into();
    let queue = &fixture.agents.agent_queue;
    let admission = queue.request_measured(&repository, Some(serving), measured, false, |_| {});
    admission.admit_now();
    admission
}

/// An idle agent whose command ends within the hold keeps running.
#[tokio::test]
async fn an_idle_agent_whose_command_ends_soon_keeps_running() {
    let fixture = Fixture::new().await;
    let (chat, execution) = idle_chat(&fixture, "pair").await;
    let _command = running_command(&fixture, &chat, Duration::from_secs(2 * 60));

    (fixture.agents.stop_idle_agents(&*fixture.daemon, later()))
        .await
        .unwrap();

    assert!(!*execution.stop.borrow());
}

/// An idle agent whose command ends after the hold sleeps.
#[tokio::test]
async fn an_idle_agent_whose_command_ends_later_sleeps() {
    let fixture = Fixture::new().await;
    let (chat, execution) = idle_chat(&fixture, "pair").await;
    let _command = running_command(&fixture, &chat, Duration::from_secs(30 * 60));

    (fixture.agents.stop_idle_agents(&*fixture.daemon, later()))
        .await
        .unwrap();

    assert!(*execution.stop.borrow());
}

/// An idle agent that ran `shoal sleep` sleeps whatever its command.
#[tokio::test]
async fn an_idle_agent_that_asked_to_sleep_sleeps_beside_a_command_ending_soon() {
    let fixture = Fixture::new().await;
    let (chat, execution) = idle_chat(&fixture, "pair").await;
    let _command = running_command(&fixture, &chat, Duration::from_secs(2 * 60));
    let selector = SpaceSelector::id(&chat);
    (fixture.agents)
        .sleep(&*fixture.daemon, &selector, Some(Sleep::Turn), None)
        .await
        .unwrap();

    (fixture.agents.stop_idle_agents(&*fixture.daemon, later()))
        .await
        .unwrap();

    assert!(*execution.stop.borrow());
}
