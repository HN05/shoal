use crate::daemon::scope::Caller;
use crate::daemon::{
    Manager,
    test_support::{manager, repository},
};
use crate::forge::items::link::Selection;
use crate::model::Workspace;
use shoal_protocol::space_names::SpaceSelector;

/// A workspace whose repository holds messages for `settle` seconds.
async fn settling_workspace(temp: &tempfile::TempDir, manager: &Manager, settle: u64) -> Workspace {
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let config = format!("[alerts]\nsettle_seconds = {settle}\n");
    manager
        .write_local_config(&repo.id, Some(config))
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "receiver".into(), None, None, None)
        .await
        .unwrap()
}

/// Move the workspace's messages `seconds` into the past.
async fn age_messages(manager: &Manager, workspace: &Workspace, seconds: i64) {
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            let state = db.state();
            let ago = std::time::Duration::from_secs(seconds as u64);
            for kept in shoal_daemon_base::alerts::of_recipient(&state, Some(&id)) {
                let created_at = kept.created_at - ago;
                kept.clone().recorded_at(created_at).seed(db);
            }
            Ok(())
        })
        .await
        .unwrap();
}

/// Return once a wake prompt is due for the workspace's agent.
async fn wake_due(manager: &Manager, workspace: &Workspace) {
    // A hang guard only: the wake settles within two seconds.
    let selected = SpaceSelector::id(&workspace.id);
    let wait = manager.wait_agent_wake(&selected, true, None);
    tokio::time::timeout(std::time::Duration::from_secs(60), wait)
        .await
        .expect("the wake was due")
        .unwrap();
}

/// Settle the run on the stopped settle clock once `wait` holds it, then
/// return what `wait` returns. A wait that does not hold the run leaves
/// nothing to advance the clock past.
async fn settle_while<T>(manager: &Manager, wait: impl std::future::Future<Output = T>) -> T {
    let settled = async { tokio::join!(wait, manager.agents.settle_clock().advance()).0 };
    // A hang guard only: the clock moves as soon as the wait sleeps.
    tokio::time::timeout(std::time::Duration::from_secs(60), settled)
        .await
        .expect("the wait held the run until it settled")
}

async fn idle_agent(manager: &Manager, workspace: &Workspace) {
    manager
        .agents
        .set_agent_state(
            manager,
            &SpaceSelector::id(&workspace.id),
            crate::state::AgentState::Idle,
            None,
            None,
        )
        .await
        .unwrap();
}

async fn send(manager: &Manager, workspace: &Workspace, messages: &[&str]) {
    for &message in messages {
        manager
            .coordination
            .send_space_message(
                manager,
                Caller::root(),
                &SpaceSelector::id(&workspace.id),
                message.into(),
                Vec::new(),
            )
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn hooks_and_wake_prompts_deliver_a_run_once_it_settles() {
    let (temp, manager) = manager().await;
    let workspace = settling_workspace(&temp, &manager, 60).await;
    idle_agent(&manager, &workspace).await;
    send(
        &manager,
        &workspace,
        &["Request 1 approved", "Request 2 approved"],
    )
    .await;
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(delivered.alerts.is_empty(), "{delivered:?}");
    // `shoal alert list` reads a run before it settles.
    assert_eq!(
        manager
            .agents
            .agent_messages(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .len(),
        2
    );

    age_messages(&manager, &workspace, 60).await;
    wake_due(&manager, &workspace).await;
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let messages = delivered.alerts.iter().map(|message| &message.message);
    assert_eq!(
        messages.collect::<Vec<_>>(),
        ["Request 1 approved", "Request 2 approved"]
    );
}

#[tokio::test]
async fn a_wait_returns_a_run_once_it_settles() {
    let (temp, manager) = manager().await;
    let workspace = settling_workspace(&temp, &manager, 60).await;
    manager.agents.settle_clock().stop();
    send(
        &manager,
        &workspace,
        &["Request 1 approved", "Request 2 approved"],
    )
    .await;
    let selection = Selection::default();
    let selected = SpaceSelector::id(&workspace.id);
    let wait = manager
        .links
        .wait_items(&*manager, &selected, &selection, None, None);
    let updates = settle_while(&manager, wait).await.unwrap();
    assert_eq!(updates.alerts.len(), 2, "{updates:?}");
}

#[tokio::test]
async fn a_wake_prompt_follows_a_run_that_settles_while_it_waits() {
    let (temp, manager) = manager().await;
    let workspace = settling_workspace(&temp, &manager, 60).await;
    idle_agent(&manager, &workspace).await;
    manager.agents.settle_clock().stop();
    send(&manager, &workspace, &["Request 1 approved"]).await;
    // No signal announces that the run settles.
    let selected = SpaceSelector::id(&workspace.id);
    let wake = manager.wait_agent_wake(&selected, true, None);
    settle_while(&manager, wake).await.unwrap();
}

#[tokio::test]
async fn a_wake_prompt_does_not_wait_for_the_pr_gate() {
    let (temp, manager) = manager().await;
    let workspace = settling_workspace(&temp, &manager, 60).await;
    idle_agent(&manager, &workspace).await;
    send(&manager, &workspace, &["Request 1 approved"]).await;
    age_messages(&manager, &workspace, 60).await;
    // Cleanup or an item change holds the gate for minutes.
    let _held = manager.claims.space_items([&workspace.id]).await.unwrap();
    wake_due(&manager, &workspace).await;
}
