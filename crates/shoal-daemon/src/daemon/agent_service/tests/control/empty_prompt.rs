use crate::daemon::scope::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::executions::{NewSession, TrackedAgent};
use std::time::Duration;

use crate::{
    daemon::{
        Manager,
        executions::ExecutionKind,
        test_support::{manager, repository},
    },
    model::Workspace,
    protocol::TurnEnd,
    state::AgentState,
};
use shoal_protocol::protocol::AlertTarget;
use shoal_protocol::space_names::SpaceSelector;

/// An agent in `workspace` whose new session opens as `opened`, which its
/// session start reports idle.
async fn opened_agent(manager: &Manager, workspace: &Workspace, opened: NewSession) -> ExecutionId {
    let selector = SpaceSelector::id(&workspace.id);
    let execution = manager
        .agents
        .begin_execution(
            manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = execution.plan.id;
    let agent = TrackedAgent {
        new_session: Some(opened),
        ..TrackedAgent::named("claude")
    };
    let (space, name) = (&workspace.id, &workspace.name);
    (manager.agents)
        .track_agent(manager, &id, &agent, space, name, true, Duration::ZERO)
        .await;
    (manager.agents)
        .set_agent_state(manager, &selector, AgentState::Idle, Some(id.clone()), None)
        .await
        .unwrap();
    id
}

async fn message(manager: &Manager, workspace: &Workspace) {
    let selector = SpaceSelector::id(&workspace.id);
    let text = "Rebase onto main".to_owned();
    (manager.coordination)
        .send_space_message(manager, Caller::root(), &selector, text, Vec::new())
        .await
        .unwrap();
}

/// Wait until whether a wake is `due` for the agent `hooked` runs.
async fn wake(manager: &Manager, workspace: &Workspace, hooked: &ExecutionId, due: bool) {
    let selector = SpaceSelector::id(&workspace.id);
    let wait = manager.wait_agent_wake(&selector, due, Some(hooked));
    // A hang guard only: each wait answers the state it is given.
    tokio::time::timeout(Duration::from_secs(60), wait)
        .await
        .expect("wait ended")
        .unwrap();
}

async fn workspace(manager: &Manager, root: &std::path::Path) -> Workspace {
    let checkout = repository(root, "fix-repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "fix".into(), None, None, None)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_agent_at_its_empty_prompt_is_due_a_wake_until_its_first_turn() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, temp.path()).await;
    let id = opened_agent(&manager, &workspace, NewSession::Unprompted).await;
    message(&manager, &workspace).await;
    wake(&manager, &workspace, &id, true).await;
    let selector = SpaceSelector::id(&workspace.id);
    (manager.agents)
        .set_agent_state(
            &*manager,
            &selector,
            AgentState::Working,
            Some(id.clone()),
            None,
        )
        .await
        .unwrap();
    (manager.agents)
        .end_agent_turn(
            &*manager,
            &selector,
            Some(id.clone()),
            None,
            TurnEnd::default(),
        )
        .await
        .unwrap();
    message(&manager, &workspace).await;
    // Its hook wakes it after a turn.
    wake(&manager, &workspace, &id, false).await;
}

#[tokio::test]
async fn a_prompted_launch_leaves_waking_the_agent_to_its_hooks() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, temp.path()).await;
    let id = opened_agent(&manager, &workspace, NewSession::Prompted).await;
    message(&manager, &workspace).await;
    wake(&manager, &workspace, &id, false).await;
}

/// Send a message down to the agent of `workspace` without `--wake`, saying
/// whether it wakes the agent.
async fn sent_wakes(manager: &Manager, workspace: &Workspace) -> bool {
    let to = AlertTarget::Space {
        space: SpaceSelector::id(&workspace.id),
    };
    let outgoing = crate::daemon::alerts::Outgoing::text("Rebase onto main".into());
    let sent = (manager.coordination)
        .send_alert(manager, Caller::root(), to, outgoing)
        .await
        .unwrap();
    let woken = manager
        .agents
        .unread_messages(&workspace.id)
        .await
        .unwrap()
        .wakes;
    let reached = [&sent.reached.now, &sent.reached.on_start];
    let reported = reached
        .iter()
        .flat_map(|spaces| spaces.iter())
        .all(|space| space.wakes);
    assert_eq!(reported, woken, "{sent:?}");
    woken
}

/// Queue the launch of `agent` in `workspace`, without the check that it
/// is on PATH, which CI lacks.
async fn queue_launch(manager: &Manager, workspace: &Workspace, agent: &str) {
    let launch = crate::protocol::operations::QueuedLaunch::new(agent.into());
    let request = shoal_agents::queue::agents::queued_agent_request(
        workspace,
        launch,
        None,
        &Default::default(),
    );
    manager.agents.queue_add(manager, request).await.unwrap();
}

#[tokio::test]
async fn a_message_wakes_an_agent_that_waits_in_the_queue_to_launch() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, temp.path()).await;
    queue_launch(&manager, &workspace, "claude").await;
    assert!(sent_wakes(&manager, &workspace).await);
}

#[tokio::test]
async fn a_message_waits_for_a_queued_agent_shoal_cannot_prompt() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, temp.path()).await;
    // A tool without an integration takes no wake prompt.
    queue_launch(&manager, &workspace, "my-tool").await;
    assert!(!sent_wakes(&manager, &workspace).await);
}

#[tokio::test]
async fn a_message_waits_for_an_agent_whose_empty_prompt_awaits_the_user() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, temp.path()).await;
    opened_agent(&manager, &workspace, NewSession::AwaitsUser).await;
    assert!(!sent_wakes(&manager, &workspace).await);
}

#[tokio::test]
async fn a_message_wakes_an_agent_that_has_taken_no_turn_without_being_asked_to() {
    let (temp, manager) = manager().await;
    let workspace = workspace(&manager, temp.path()).await;
    let id = opened_agent(&manager, &workspace, NewSession::Unprompted).await;
    assert!(sent_wakes(&manager, &workspace).await);
    let selector = SpaceSelector::id(&workspace.id);
    (manager.agents)
        .set_agent_state(&*manager, &selector, AgentState::Working, Some(id), None)
        .await
        .unwrap();
    let unread = manager.agents.unread_messages(&workspace.id).await.unwrap();
    let delivered = unread
        .alerts
        .iter()
        .map(shoal_protocol::alerts::MarkedAlert::of)
        .collect();
    (manager.agents)
        .mark_agent_messages_delivered(&*manager, &selector, delivered)
        .await
        .unwrap();
    // Once it took a turn, a message waits for its next activity.
    assert!(!sent_wakes(&manager, &workspace).await);
}
