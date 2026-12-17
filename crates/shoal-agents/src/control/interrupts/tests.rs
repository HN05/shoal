use super::ExpectedTurn;
use crate::executions::ExecutionKind;
use crate::model::Workspace;
use crate::protocol::TurnEnd;
use crate::stand_in::Fixture;
use crate::state::AgentState;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::sessions::{HostName, Origin};
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;
use std::time::Duration;

/// A tracked agent `name` in `workspace`.
async fn agent(fixture: &Arc<Fixture>, workspace: &Workspace, name: &str) -> ExecutionId {
    let id = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap()
        .plan
        .id;
    fixture
        .agents
        .track_agent(
            &*fixture.daemon,
            &id,
            &shoal_protocol::executions::TrackedAgent::named(name),
            &workspace.id,
            &workspace.name,
            true,
            Duration::ZERO,
        )
        .await;
    id
}

async fn workspace(fixture: &Arc<Fixture>, name: &str) -> Workspace {
    fixture.workspace(name).await
}

/// The turn state and interruption of the workspace's only agent.
async fn turn(fixture: &Arc<Fixture>, workspace: &Workspace) -> (Option<AgentState>, bool) {
    let agents = fixture
        .agents
        .space_agents(&*fixture.daemon, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let [agent] = agents.as_slice() else {
        panic!("expected one agent: {agents:?}");
    };
    (agent.state, agent.interrupted)
}

#[tokio::test]
async fn an_interrupt_leaves_the_agent_idle_until_a_turn_starts_or_ends() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let id = agent(&fixture, &workspace, "claude").await;
    let selected = SpaceSelector::id(&workspace.id);
    let report = |state| {
        fixture
            .agents
            .set_agent_state(&*fixture.daemon, &selected, state, Some(id.clone()), None)
    };
    report(AgentState::Working).await.unwrap();
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Working), false)
    );

    let status = fixture
        .agents
        .interrupt_turn(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            id.clone(),
        )
        .await
        .unwrap();
    assert_eq!(status.state, AgentState::Idle);
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Idle), true)
    );
    assert!(fixture.agents.turn_interrupted(&id).await);

    // Claude Code's notice of a waiting prompt reports idle again.
    report(AgentState::Idle).await.unwrap();
    assert!(fixture.agents.turn_interrupted(&id).await);
    report(AgentState::Working).await.unwrap();
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Working), false)
    );

    fixture
        .agents
        .interrupt_turn(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            id.clone(),
        )
        .await
        .unwrap();
    fixture
        .agents
        .end_agent_turn(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            Some(id.clone()),
            None,
            TurnEnd::default(),
        )
        .await
        .unwrap();
    assert!(!fixture.agents.turn_interrupted(&id).await);
}

#[tokio::test]
async fn an_interrupt_names_an_agent_of_the_workspace() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let other = workspace_with_agent(&fixture).await;
    fixture
        .agents
        .interrupt_turn(&*fixture.daemon, &SpaceSelector::id(&workspace.id), other)
        .await
        .unwrap_err();
}

async fn workspace_with_agent(fixture: &Arc<Fixture>) -> ExecutionId {
    let other = workspace(fixture, "other").await;
    agent(fixture, &other, "claude").await
}

#[tokio::test]
async fn an_interrupt_names_a_chats_agent_as_it_is_listed() {
    let fixture = Arc::new(Fixture::new().await);
    let repo = fixture.repository().await;
    let chat = fixture.chat_in("talk", "chat", Some(&repo)).await;
    let other = fixture.workspace("other").await;
    let other = agent(&fixture, &other, "claude").await;
    (fixture.agents)
        .interrupt_turn(&*fixture.daemon, &SpaceSelector::id(&chat), other)
        .await
        .unwrap_err();
}

/// A tracked Claude Code agent in `workspace`, running in `place`.
async fn placed_agent(
    fixture: &Arc<Fixture>,
    workspace: &Workspace,
    place: shoal_protocol::sessions::Origin,
) -> ExecutionId {
    let request = crate::executions::ExecutionRequest {
        place: Some(crate::places::ExecutionPlace {
            origin: place,
            agent: true,
        }),
        ..Default::default()
    };
    let (daemon, selector) = (&*fixture.daemon, SpaceSelector::id(&workspace.id));
    let started = (fixture.agents)
        .begin_execution_placed(
            daemon,
            &selector,
            None,
            ExecutionKind::Command,
            Caller::root(),
            request,
        )
        .await
        .unwrap();
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    let id = started.plan.id;
    (fixture.agents)
        .track_agent(
            daemon,
            &id,
            &agent,
            &workspace.id,
            &workspace.name,
            true,
            Duration::ZERO,
        )
        .await;
    id
}

/// Report the agent `id` of `workspace` working on a turn.
async fn working(fixture: &Arc<Fixture>, workspace: &Workspace, id: &ExecutionId) {
    (fixture.agents)
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            AgentState::Working,
            Some(id.clone()),
            None,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn an_interrupt_types_the_agents_key_into_its_place() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let place = Origin::created(HostName::Zmx, "fix".into());
    let id = placed_agent(&fixture, &workspace, place.clone()).await;
    working(&fixture, &workspace, &id).await;
    let selected = SpaceSelector::id(&workspace.id);

    (fixture.agents)
        .check_interrupt(&*fixture.daemon, &selected)
        .await
        .unwrap();
    assert!(fixture.recorded.typed.lock().unwrap().is_empty());
    let interrupted = (fixture.agents)
        .interrupt_turns(&*fixture.daemon, &selected, None)
        .await
        .unwrap();
    assert_eq!(
        interrupted.turns,
        vec![crate::model::TurnInterruption {
            agent: "claude".parse().unwrap(),
            error: None,
        }]
    );
    assert_eq!(
        *fixture.recorded.typed.lock().unwrap(),
        vec![(place, "\x1b".to_owned())]
    );
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Idle), true)
    );
}

#[tokio::test]
async fn a_turn_whose_agent_runs_in_no_place_is_refused_and_left_running() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let id = agent(&fixture, &workspace, "claude").await;
    working(&fixture, &workspace, &id).await;
    let selected = SpaceSelector::id(&workspace.id);

    (fixture.agents)
        .check_interrupt(&*fixture.daemon, &selected)
        .await
        .unwrap_err();
    let interrupted = (fixture.agents)
        .interrupt_turns(&*fixture.daemon, &selected, None)
        .await
        .unwrap();
    let [refused] = interrupted.turns.as_slice() else {
        panic!("expected one turn: {interrupted:?}");
    };
    let error = refused.error.as_deref().unwrap_or_default();
    assert!(error.contains("no terminal session"), "{error}");
    assert!(fixture.recorded.typed.lock().unwrap().is_empty());
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Working), false)
    );
}

#[tokio::test]
async fn manual_sleep_interrupts_a_working_turn_once_and_leaves_an_idle_agent_alone() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let place = Origin::created(HostName::Zmx, "fix".into());
    let id = placed_agent(&fixture, &workspace, place).await;
    working(&fixture, &workspace, &id).await;
    let selected = SpaceSelector::id(&workspace.id);
    let manual = Some(crate::state::Sleep::Manual);
    for _ in 0..2 {
        fixture
            .agents
            .request_sleep(&*fixture.daemon, &selected, manual, None, true)
            .await
            .unwrap();
        assert!(fixture.agents.wakes_held(&workspace.id).await.unwrap());
        assert_eq!(
            turn(&fixture, &workspace).await,
            (Some(AgentState::Idle), true)
        );
    }
    assert_eq!(fixture.recorded.typed.lock().unwrap().len(), 1);
}

fn thread(item: u32) -> shoal_protocol::item_numbers::ItemNumber {
    shoal_protocol::item_numbers::ItemNumber {
        space: shoal_ids::space_ids::SpaceNumber::new(3),
        item,
    }
}

/// A placed agent working in `workspace` for the thread `s3/t7`;
/// the turn it is in, which an interrupt for it expects.
async fn working_for_thread(
    fixture: &Arc<Fixture>,
    workspace: &Workspace,
) -> (ExecutionId, ExpectedTurn) {
    let place = Origin::created(HostName::Zmx, "fix".into());
    let id = placed_agent(fixture, workspace, place).await;
    working(fixture, workspace, &id).await;
    (fixture.recorded.current_threads.lock().unwrap()).insert(workspace.id.clone(), thread(7));
    let turn = crate::turn_state::turn_of(&fixture.agents.store.state(), &workspace.id).0;
    (
        id,
        ExpectedTurn {
            thread: thread(7),
            turn: turn.unwrap(),
        },
    )
}

/// Interrupt the turns of `workspace` that `expected` names.
async fn interrupt_expected(
    fixture: &Arc<Fixture>,
    workspace: &Workspace,
    expected: ExpectedTurn,
) -> anyhow::Result<crate::model::InterruptedTurns> {
    let selected = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .interrupt_turns(&*fixture.daemon, &selected, Some(&expected))
        .await
}

#[tokio::test]
async fn an_interrupt_for_the_turn_the_agent_runs_takes_it() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let (_, expected) = working_for_thread(&fixture, &workspace).await;

    interrupt_expected(&fixture, &workspace, expected)
        .await
        .unwrap();

    assert_eq!(fixture.recorded.typed.lock().unwrap().len(), 1);
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Idle), true)
    );
}

#[tokio::test]
async fn an_interrupt_for_a_thread_the_agent_left_leaves_it_running() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let (_, expected) = working_for_thread(&fixture, &workspace).await;
    (fixture.recorded.current_threads.lock().unwrap()).insert(workspace.id.clone(), thread(8));

    let refused = interrupt_expected(&fixture, &workspace, expected)
        .await
        .unwrap_err();

    assert_eq!(
        crate::refusal::Reason::of(&refused),
        Some(crate::refusal::Reason::NotFound)
    );
    assert!(fixture.recorded.typed.lock().unwrap().is_empty());
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Working), false)
    );
}

#[tokio::test]
async fn an_interrupt_for_an_earlier_turn_on_the_thread_leaves_the_next_running() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture, "fix").await;
    let (id, expected) = working_for_thread(&fixture, &workspace).await;
    (fixture.agents)
        .end_agent_turn(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            Some(id.clone()),
            None,
            TurnEnd::default(),
        )
        .await
        .unwrap();
    working(&fixture, &workspace, &id).await;

    let refused = interrupt_expected(&fixture, &workspace, expected)
        .await
        .unwrap_err();

    assert_eq!(
        crate::refusal::Reason::of(&refused),
        Some(crate::refusal::Reason::NotFound)
    );
    assert!(fixture.recorded.typed.lock().unwrap().is_empty());
    assert_eq!(
        turn(&fixture, &workspace).await,
        (Some(AgentState::Working), false)
    );
}
