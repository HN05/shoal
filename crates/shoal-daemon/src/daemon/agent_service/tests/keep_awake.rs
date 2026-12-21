use shoal_agents::keep_awake::{Work, contributions::Following};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::seeds;
use std::time::Duration;

use crate::{
    daemon::{
        Manager,
        test_support::{manager, repository},
    },
    state::AgentState,
    time::UnixTime,
};

/// Whether agents have work, as `following` keeps it, which a full read
/// of every space must match.
async fn has_work(manager: &Manager, following: &mut Following) -> bool {
    let agents = &manager.agents;
    let kept = following.current(agents).await.unwrap().clone();
    let full = Following::new(agents)
        .current(agents)
        .await
        .unwrap()
        .clone();
    assert_eq!(kept, full);
    kept.has(Work::TurnsAndWatches)
}

async fn watch_pr(manager: &Manager, workspace: &crate::model::Workspace) {
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_links::pr::record::put_json(
                db,
                &id,
                serde_json::from_str(r#"{"urls":["https://example.com/o/r/pulls/1"]}"#)?,
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn workspace(manager: &Manager, temp: &tempfile::TempDir) -> crate::model::Workspace {
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap()
}

async fn report(manager: &Manager, workspace: &crate::model::Workspace, state: AgentState) {
    manager
        .agents
        .set_agent_state(
            manager,
            &SpaceSelector::id(&workspace.id),
            state,
            None,
            None,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn an_idle_agent_has_work_while_its_watched_pr_is_open() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let workspace = workspace(&manager, &temp).await;
    report(&manager, &workspace, AgentState::Idle).await;
    watch_pr(&manager, &workspace).await;
    // A PR no poll has seen yet is open.
    assert!(has_work(&manager, &mut following).await);
    use crate::forge::updates::SnapshotState;
    for (state, work) in [(SnapshotState::Open, true), (SnapshotState::Merged, false)] {
        let id = workspace.id.clone();
        let mut snapshot = shoal_forge::updates::Snapshot::default();
        snapshot.adopt_state(Some(state));
        manager
            .store
            .write(move |tx| {
                let url = "https://example.com/o/r/pulls/1";
                shoal_links::wait::background::save_observation(tx, &id, url, &snapshot)
            })
            .await
            .unwrap();
        assert_eq!(has_work(&manager, &mut following).await, work, "{state}");
    }
    // An agent waiting for the user cannot take the PR's activity.
    report(&manager, &workspace, AgentState::Waiting).await;
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            let url = "https://example.com/o/r/pulls/1".to_owned();
            shoal_links::records::forget_activity(db, &id, &[url]);
            Ok(())
        })
        .await
        .unwrap();
    assert!(!has_work(&manager, &mut following).await);
}

#[tokio::test]
async fn an_idle_agent_has_work_from_a_child_without_its_own_agent() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let parent = workspace(&manager, &temp).await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    report(&manager, &parent, AgentState::Idle).await;
    watch_pr(&manager, &child).await;
    assert!(has_work(&manager, &mut following).await);
    // Once the child reports its own agent, that agent receives the PR.
    report(&manager, &child, AgentState::Waiting).await;
    assert!(!has_work(&manager, &mut following).await);
}

/// Record the space `child` below `parent`.
async fn place_below(manager: &Manager, child: &SpaceId, parent: &SpaceId) {
    let (child, parent) = (child.clone(), parent.clone());
    (manager.store)
        .write(move |tx| seeds::parent(tx, &child, &parent))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_childs_pr_reaches_the_agent_above_it_until_it_moves_or_goes() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let parent = workspace(&manager, &temp).await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    report(&manager, &parent, AgentState::Idle).await;
    watch_pr(&manager, &child).await;
    assert!(has_work(&manager, &mut following).await);
    place_below(&manager, &child.id, &SpaceId::root()).await;
    assert!(!has_work(&manager, &mut following).await);
    place_below(&manager, &child.id, &parent.id).await;
    assert!(has_work(&manager, &mut following).await);
    let id = child.id.clone();
    (manager.store)
        .write(move |tx| seeds::forget_space(tx, &id))
        .await
        .unwrap();
    assert!(!has_work(&manager, &mut following).await);
}

#[tokio::test]
async fn a_chats_agent_has_work_as_a_workspaces_does() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    for (state, work) in [(AgentState::Working, true), (AgentState::Idle, false)] {
        manager
            .agents
            .set_agent_state(&*manager, &SpaceSelector::id(&chat.id), state, None, None)
            .await
            .unwrap();
        assert_eq!(has_work(&manager, &mut following).await, work, "{state}");
    }
}

/// A heavy agent, which sleeps once it stays idle while the user is away.
fn worker() -> shoal_protocol::executions::TrackedAgent {
    shoal_protocol::executions::TrackedAgent {
        mode: "worker".into(),
        ..shoal_protocol::executions::TrackedAgent::named("claude")
    }
}

/// Run an agent that Shoal restores in the space `id` named `name`, which
/// reports `state`.
async fn run_agent(
    manager: &Manager,
    id: &SpaceId,
    name: &shoal_protocol::space_names::SpaceName,
    state: AgentState,
) -> crate::daemon::executions::StartedExecution {
    let execution = (manager.agents)
        .begin_agent_execution(manager, id.as_str())
        .await
        .unwrap();
    let agent = worker();
    let restores = true;
    (manager.agents)
        .track_agent(
            manager,
            &execution.plan.id,
            &agent,
            id,
            name,
            restores,
            Duration::ZERO,
        )
        .await;
    let selector = SpaceSelector::id(id);
    let reported = Some(execution.plan.id.clone());
    (manager.agents)
        .set_agent_state(manager, &selector, state, reported, None)
        .await
        .unwrap();
    execution
}

/// The incident of #6135: a workspace below a chat, with a reviewer
/// workspace of its own below it, waits on its assigned PR while the user
/// is away, until Shoal puts its idle agent to sleep and the session of
/// the wrapper that waits to restore it ends.
#[tokio::test]
async fn an_agent_put_to_sleep_keeps_the_machine_awake_for_its_open_pr() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let checkout = repository(temp.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "orchestrate".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    manager.agents.end_executions(&*manager, &chat.id).await;
    run_agent(&manager, &chat.id, &chat.name, AgentState::Idle).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix".into(), None, None, None)
        .await
        .unwrap();
    place_below(&manager, &workspace.id, &chat.id).await;
    let reviewer = manager
        .create_workspace(&repo.id, "review".into(), None, None, None)
        .await
        .unwrap();
    place_below(&manager, &reviewer.id, &workspace.id).await;
    run_agent(&manager, &reviewer.id, &reviewer.name, AgentState::Idle).await;
    let execution = run_agent(
        &manager,
        &workspace.id,
        &workspace.name,
        AgentState::Working,
    )
    .await;
    watch_pr(&manager, &workspace).await;
    assert!(has_work(&manager, &mut following).await, "working");
    let selector = SpaceSelector::id(&workspace.id);
    let reported = Some(execution.plan.id.clone());
    (manager.agents)
        .set_agent_state(&*manager, &selector, AgentState::Idle, reported, None)
        .await
        .unwrap();
    assert!(has_work(&manager, &mut following).await, "idle");

    let later = UnixTime::now() + Duration::from_secs(60);
    (manager.agents)
        .stop_idle_agents(&*manager, later)
        .await
        .unwrap();
    assert!(*execution.stop.borrow(), "its idle agent sleeps");
    assert!(has_work(&manager, &mut following).await, "stopping");
    let id = &execution.plan.id;
    pause(&manager, &workspace, id).await;
    assert!(has_work(&manager, &mut following).await, "asleep");
    let environment = Default::default();
    (manager.agents)
        .leave_restore_to_queue(&*manager, id, &environment)
        .await;
    manager
        .agents
        .end_test_execution(&*manager, id.clone())
        .await;
    assert!(has_work(&manager, &mut following).await, "its wrapper gone");
}

/// Save the agent that `execution` runs in `workspace`, and queue its
/// restore, as its wrapper does once an idle sleep stopped it.
async fn pause(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    execution: &shoal_ids::execution_ids::ExecutionId,
) {
    use shoal_agents::saved_agents::{pauses::Halt, saving::PausedAgent};
    let agent = worker();
    let halt = Halt::Protection {
        recover: true,
        cause: EndCause::IdleSleep,
    };
    let paused = PausedAgent {
        space: &workspace.id,
        execution,
        agent: &agent,
        halt: &halt,
        restores: true,
        environment: Default::default(),
    };
    (manager.agents)
        .save_paused_agent(manager, paused)
        .await
        .unwrap();
    (manager.agents)
        .queue_agent_restore(manager, execution)
        .await
        .unwrap();
}
