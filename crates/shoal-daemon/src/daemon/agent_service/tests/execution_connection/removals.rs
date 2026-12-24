//! The end of an agent whose space's removal stopped it.
use super::{RunningAgent, read, running_agent_in};
use crate::daemon::lifecycle::Removal;
use crate::daemon::notifications::AlertKind;
use crate::daemon::test_support::{manager, repository};
use crate::daemon::workspace_files::Attacher;
use crate::daemon::{Manager, executions::ExecutionKind, scope::Caller};
use crate::model::HoldPlacer;
use crate::protocol::{self, Control, ExecutionEvent};
use crate::removal::{InspectionPolicy, NOTHING};
use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::alerts::Alert;
use shoal_protocol::assignments::Done;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;

/// A tracked agent in `workspace` that runs while the returned execution
/// lives, without a wrapper.
async fn tracked_agent(
    manager: &Manager,
    workspace: &crate::model::Workspace,
) -> crate::daemon::executions::StartedExecution {
    let execution = (manager.agents)
        .begin_execution(
            manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    (manager.agents)
        .track_agent(
            manager,
            &execution.plan.id,
            &TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            false,
            std::time::Duration::ZERO,
        )
        .await;
    execution
}

/// A workspace of a new repository.
async fn workspace(manager: &Manager, root: &std::path::Path) -> crate::model::Workspace {
    let path = repository(root, "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap()
}

async fn child(manager: &Manager, parent: &SpaceSelector, name: &str) -> crate::model::Workspace {
    (manager.spaces)
        .create_child(manager, parent, name.into(), None, Default::default())
        .await
        .unwrap()
}

async fn mark_done(manager: &Manager, space: &SpaceSelector) {
    let done = Done {
        cleanup: true,
        ..Done::default()
    };
    (manager.spaces)
        .mark_space_done(manager, space, done, &Attacher::User)
        .await
        .unwrap();
}

/// Runs a completion sweep, whose stop the reviewer's command dies of.
async fn sweep_killing(manager: &Arc<Manager>, reviewer: RunningAgent) {
    let sweeping = tokio::spawn({
        let manager = manager.clone();
        async move { manager.spaces.sweep_completed(&*manager).await }
    });
    dies_of_the_stop(reviewer, sweeping).await;
}

/// The reviewer's command dies of the stop `removing` asks before its
/// wrapper saves it, and `removing` then ends.
async fn dies_of_the_stop<T>(
    mut reviewer: RunningAgent,
    removing: tokio::task::JoinHandle<anyhow::Result<T>>,
) {
    assert!(matches!(
        read(&mut reviewer.wrapper_side).await,
        Control::Pause { .. }
    ));
    let killed = ExecutionEvent::Finished {
        exit_code: 143,
        error: None,
        memory: None,
    };
    protocol::write(reviewer.wrapper_side.get_mut(), &killed)
        .await
        .unwrap();
    assert!(matches!(
        read(&mut reviewer.wrapper_side).await,
        Control::Finished { .. }
    ));
    guard("the reviewer's execution", reviewer.executing)
        .await
        .unwrap()
        .unwrap();
    guard("the removal", removing).await.unwrap().unwrap();
}

fn exits(alerts: &[Alert]) -> usize {
    (alerts.iter())
        .filter(|alert| alert.kind == AlertKind::AgentExited)
        .count()
}

/// The incident of #6258: cleanup took the reviewer workspace below a done
/// workspace, whose agent its reviewer's exit then woke. A hold keeps the
/// done workspace while cleanup takes the one below, as its closed PR did.
#[tokio::test]
async fn cleanup_below_a_done_space_wakes_nothing_and_the_space_goes_after() {
    let (root, manager) = manager().await;
    let parent = workspace(&manager, root.path()).await;
    let parent_selector = SpaceSelector::id(&parent.id);
    let child = child(&manager, &parent_selector, "review").await;
    let parent_agent = tracked_agent(&manager, &parent).await;
    let reviewer = running_agent_in(&manager, child.clone(), None, true).await;
    mark_done(&manager, &parent_selector).await;
    let hold = (manager.spaces)
        .acquire_hold(
            &*manager,
            &parent_selector,
            "review".into(),
            None,
            HoldPlacer::User,
        )
        .await
        .unwrap();
    sweep_killing(&manager, reviewer).await;
    assert!(!child.path.exists());
    assert!(parent.path.exists());
    let woken = (manager.agents)
        .agent_messages(&*manager, &parent_selector)
        .await
        .unwrap();
    assert_eq!(woken, []);

    // Once its agent stops and the hold goes, the next sweep takes it.
    drop(parent_agent);
    (manager.spaces)
        .release_hold(&*manager, &parent_selector, hold.name, HoldPlacer::User)
        .await
        .unwrap();
    guard(
        "the completed spaces' sweep",
        manager.spaces.sweep_completed(&*manager),
    )
    .await
    .unwrap();
    assert!(!parent.path.exists());
    let alerts = manager.notifications.list(true, 100).await.unwrap();
    assert_eq!(exits(&alerts), 0, "{alerts:?}");
}

/// The incident of #6292: cleanup took an agentless done workspace with its
/// reviewer, whose exit then woke the coordinator above.
#[tokio::test]
async fn cleanup_of_an_agentless_done_space_leaves_its_coordinator_asleep() {
    let (root, manager) = manager().await;
    let lead = workspace(&manager, root.path()).await;
    let lead_selector = SpaceSelector::id(&lead.id);
    let done = child(&manager, &lead_selector, "agentless").await;
    let done_selector = SpaceSelector::id(&done.id);
    let child = child(&manager, &done_selector, "review").await;
    let _lead_agent = tracked_agent(&manager, &lead).await;
    let reviewer = running_agent_in(&manager, child.clone(), None, true).await;
    mark_done(&manager, &done_selector).await;
    sweep_killing(&manager, reviewer).await;
    assert!(!child.path.exists());
    assert!(!done.path.exists());
    let woken = (manager.agents)
        .agent_messages(&*manager, &lead_selector)
        .await
        .unwrap();
    assert_eq!(exits(&woken), 0, "{woken:?}");
}

/// Shoal announces none of the removals someone asks for, so the end of the
/// agent a user's `shoal rm` stops still tells the coordinator above.
#[tokio::test]
async fn a_manual_removal_still_alerts_the_coordinator_of_the_agent_it_stops() {
    let (root, manager) = manager().await;
    let lead = workspace(&manager, root.path()).await;
    let lead_selector = SpaceSelector::id(&lead.id);
    let child = child(&manager, &lead_selector, "review").await;
    let _lead_agent = tracked_agent(&manager, &lead).await;
    let reviewer = running_agent_in(&manager, child.clone(), None, true).await;
    let removing = tokio::spawn({
        let manager = manager.clone();
        let child = SpaceSelector::id(&child.id);
        async move {
            let removal = Removal::Manual {
                unsaved: &NOTHING,
                inspection: InspectionPolicy::GitOnly,
                release_holds: true,
                taking: None,
                for_repository: false,
                moved: None,
                lives_on: false,
            };
            manager.spaces.remove(&*manager, &child, removal).await
        }
    });
    dies_of_the_stop(reviewer, removing).await;
    assert!(!child.path.exists());
    let woken = (manager.agents)
        .agent_messages(&*manager, &lead_selector)
        .await
        .unwrap();
    assert_eq!(exits(&woken), 1, "{woken:?}");
}
