//! An idle agent Shoal puts to sleep comes back when an update arrives, even
//! in a done workspace and whatever the overload recovery policy says.
use super::*;
use crate::state::AgentState;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::assignments::Done;
use shoal_protocol::files::Attacher;
use shoal_protocol::space_names::SpaceSelector;

/// Report the workspace's running agent idle, then hold the workspace and
/// mark it done, and return the agent's execution.
async fn idle_in_held_done_workspace(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> ExecutionId {
    let id = manager
        .spaces
        .inspect_workspace(manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .executions[0]
        .id
        .clone();
    manager
        .agents
        .set_agent_state(
            manager,
            &SpaceSelector::id(&workspace.id),
            AgentState::Idle,
            Some(id.clone()),
            None,
        )
        .await
        .unwrap();
    manager
        .spaces
        .acquire_hold(
            manager,
            &SpaceSelector::id(&workspace.id),
            "app".into(),
            None,
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(
            manager,
            &SpaceSelector::id(&workspace.id),
            Done {
                cleanup: true,
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    id
}

/// Run the idle stop as its loop does, holding an operation, once the
/// agent's wait for the user has passed.
async fn sweep(manager: &Manager) {
    let _operation = manager.gates.operation().await;
    let later = crate::time::UnixTime::now() + std::time::Duration::from_secs(60);
    manager
        .agents
        .stop_idle_agents(manager, later)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_update_restores_an_idle_agent_stopped_in_a_held_done_workspace() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    idle_in_held_done_workspace(&manager, &workspace).await;
    // Load never recovers here, so only an update can restore the agent.
    set_recovery(&manager, false).await;
    sweep(&manager).await;
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    assert!(!launched.is_finished());
    assert!(!workspace.path.join("restored").exists());
    // The fixture runs no disk monitor; a reading finds the space free.
    let generation = manager.config_state.generation();
    manager.config_state.publish_disk_reading(Some(generation));
    manager
        .coordination
        .send_space_message(
            &*manager,
            shoal_daemon::test_daemon::Caller::user(),
            &SpaceSelector::id(&workspace.id),
            "Review requested".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    assert_eq!(bounded(launched).await.unwrap().unwrap(), 0);
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    // Shoal ended the agent, so its restore in the waiting wrapper keeps the
    // completion.
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_some()
    );
    serving.abort();
}

/// `shoal resume` of the agent says the work is not finished, so its
/// restore in the waiting wrapper withdraws the completion.
#[tokio::test]
async fn resuming_an_idle_agent_of_a_held_done_workspace_withdraws_the_completion() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let execution = idle_in_held_done_workspace(&manager, &workspace).await;
    sweep(&manager).await;
    wait_paused(&manager, &workspace).await;
    wait_restore_queued(&manager).await;
    manager
        .agents
        .queue_stopped_restore(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            &execution,
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(bounded(launched).await.unwrap().unwrap(), 0);
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
    serving.abort();
}

#[tokio::test]
async fn an_idle_agent_with_a_background_command_keeps_running() {
    let (_root, manager, workspace, serving) = fixture().await;
    let (launched, background) = launch_with_background(&manager, &workspace).await;
    let id = idle_in_held_done_workspace(&manager, &workspace).await;
    sweep(&manager).await;
    assert!(manager.agents.agent_overload(&id).await.is_none());
    assert!(crate::process::identity::alive(&background).unwrap());
    bounded(manager.agents.stop_space(
        &*manager,
        &SpaceSelector::id(&workspace.id),
        StopRequest::manual(),
    ))
    .await
    .unwrap();
    bounded(launched).await.unwrap().unwrap();
    serving.abort();
}
