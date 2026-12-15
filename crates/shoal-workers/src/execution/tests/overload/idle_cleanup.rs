//! A restore waiting for an update to an agent stopped between turns keeps
//! its workspace from no cleanup; removal cancels it and keeps the agent for
//! `shoal resume`.
use super::*;
use crate::{model::CleanupReason, state::AgentState};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn cleanup_removes_a_workspace_whose_idle_agent_waits_for_an_update() {
    let (_root, manager, workspace, serving) = fixture().await;
    ignore_fixture_files(&workspace);
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let id = stop_agent_in(&manager, &workspace, AgentState::Idle).await;
    wait_restore_waits(&manager, id.as_str()).await;
    let snapshot = manager
        .spaces
        .cleanup_candidacy(&*manager, &workspace.id)
        .await
        .unwrap()
        .unwrap();
    assert!(
        manager
            .spaces
            .merged_snapshot(&*manager, &workspace.id)
            .await
            .unwrap()
            .is_some()
    );
    bounded(manager.spaces.remove_on_request(
        &*manager,
        &SpaceSelector::id(&workspace.id),
        snapshot,
    ))
    .await
    .unwrap();
    // Removal cancelled the restore, so the waiting wrapper exits.
    bounded(launched).await.unwrap().unwrap();
    assert!(queue_is_empty(&manager).await);
    let removed = manager.spaces.removed_workspaces().await.unwrap();
    let agents = &removed[0].agents;
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].execution, id);
    assert_eq!(agents[0].record.turn, Some(AgentState::Idle));
    let restored = manager
        .restore_workspace(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let saved = manager
        .agents
        .saved_entries(&restored.space.id)
        .await
        .unwrap();
    let stopped = shoal_core::execution::recovery::stopped_agents(&saved);
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].execution, id);
    serving.abort();
}

#[tokio::test]
async fn a_workspace_being_removed_refuses_messages_for_its_stopped_agent() {
    let (_root, manager, workspace, serving) = fixture().await;
    ignore_fixture_files(&workspace);
    let home = &manager.paths.home;
    let (started, release) = (home.join("hook-started"), home.join("release"));
    let hook = home.join("wait-for-release");
    crate::test_support::install_hook_script(
        &hook,
        &format!(
            "touch '{}'\nwhile [ ! -e '{}' ]; do sleep 0.01; done\n",
            started.display(),
            release.display()
        ),
    );
    manager
        .write_local_config(
            workspace.repository_id(),
            Some(format!("hooks.pre_remove = '{}'\n", hook.display())),
        )
        .await
        .unwrap();
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let id = stop_agent_in(&manager, &workspace, AgentState::Idle).await;
    wait_restore_waits(&manager, id.as_str()).await;
    let snapshot = manager
        .spaces
        .cleanup_candidacy(&*manager, &workspace.id)
        .await
        .unwrap()
        .unwrap();
    let removal = tokio::spawn({
        let (manager, id) = (manager.clone(), workspace.id.clone());
        async move {
            manager
                .spaces
                .remove_on_request(&*manager, &SpaceSelector::id(&id), snapshot)
                .await
        }
    });
    // The hook runs once removal has reserved the workspace and cancelled
    // the restore, before its final check.
    bounded(async {
        while !started.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    let refused = manager
        .coordination
        .send_space_message(
            &*manager,
            shoal_daemon::test_daemon::Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Review requested".into(),
            Vec::new(),
        )
        .await;
    assert!(refused.is_err());
    fs::write(&release, "").unwrap();
    bounded(removal).await.unwrap().unwrap();
    bounded(launched).await.unwrap().unwrap();
    assert!(!workspace.path.exists());
    serving.abort();
}

#[tokio::test]
async fn a_restore_of_an_agent_stopped_mid_turn_keeps_its_workspace() {
    let (_root, manager, workspace, serving) = fixture().await;
    ignore_fixture_files(&workspace);
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let id = stop_agent_in(&manager, &workspace, AgentState::Working).await;
    wait_restore_waits(&manager, id.as_str()).await;
    assert_eq!(
        manager
            .spaces
            .cleanup_candidacy(&*manager, &workspace.id)
            .await
            .unwrap(),
        Err(CleanupReason::Recovering)
    );
    assert!(
        manager
            .spaces
            .merged_snapshot(&*manager, &workspace.id)
            .await
            .unwrap()
            .is_none()
    );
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

/// Keep the fixture's configuration and the agent's marker out of Git status,
/// so only the agent decides whether cleanup may remove the workspace.
fn ignore_fixture_files(workspace: &crate::model::Workspace) {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(&workspace.path)
        .output()
        .unwrap();
    assert!(output.status.success());
    let common = std::path::PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    fs::create_dir_all(common.join("info")).unwrap();
    fs::write(
        common.join("info/exclude"),
        ".shoal.toml\nresume.sh\nstarted\n",
    )
    .unwrap();
}

/// Report `turn` for the workspace's running agent, stop it as overload
/// protection does and return its execution once its restore waits in the
/// queue.
async fn stop_agent_in(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    turn: AgentState,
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
            turn,
            Some(id.clone()),
            None,
        )
        .await
        .unwrap();
    assert!(
        manager
            .agents
            .stop_for_overload(
                manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    wait_paused(manager, workspace).await;
    wait_restore_queued(manager).await;
    id
}

/// Waits until the stopped agent's wrapper waits over its link for the
/// queue to admit its restore, which it does once every process of the agent
/// is proven stopped.
#[track_caller]
pub(super) fn wait_restore_waits<'a>(
    manager: &'a Manager,
    execution: &'a str,
) -> impl Future<Output = ()> + 'a {
    bounded(async move {
        while !manager
            .agents
            .agent_queue()
            .restore_links()
            .contains(execution)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
}
