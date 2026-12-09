use crate::daemon::scope::Caller;
use shoal_daemon_base::callers::reach::Question;
use shoal_protocol::executions::TrackedAgent;
use std::sync::Arc;

use crate::daemon::{Manager, executions::ExecutionKind};
use crate::{
    daemon::test_support::{discard_agent, manager, repository, save_last_session},
    model::{CleanupReason, Workspace},
    state::AgentState,
};
use shoal_protocol::space_names::SpaceSelector;

/// A workspace `parent` and a workspace split from it.
async fn split_child(manager: &Manager, root: &std::path::Path) -> (Workspace, Workspace) {
    let checkout = repository(root, "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    (parent, child)
}

/// Run an agent the daemon tracks in `workspace` until the returned
/// execution finishes.
async fn start_agent(
    manager: &Manager,
    workspace: &Workspace,
) -> crate::daemon::executions::StartedExecution {
    let started = manager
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
    manager
        .agents
        .track_agent(
            manager,
            &started.plan.id,
            &TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            false,
            std::time::Duration::ZERO,
        )
        .await;
    started
}

/// End the agent `started` runs.
async fn finish(manager: &Manager, started: crate::daemon::executions::StartedExecution) {
    manager
        .agents
        .finish_execution(
            manager,
            started.plan.id.clone(),
            ExecutionKind::Command,
            Some(0),
        )
        .await
        .unwrap();
}

/// Why idle cleanup keeps `workspace`, or `None` when it is a candidate.
async fn kept(manager: &Manager, workspace: &Workspace) -> Option<CleanupReason> {
    manager
        .spaces
        .cleanup_candidacy(manager, &workspace.id)
        .await
        .unwrap()
        .err()
}

/// Whether lists show `workspace` as its coordinator's work: it runs no
/// agent or command of its own, and the agent above it that does its work is
/// working.
async fn parent_working(manager: &Manager, workspace: &Workspace) -> bool {
    let listed = manager
        .spaces
        .listed_spaces(manager, Caller::root(), Question::Control)
        .await
        .unwrap();
    let found = (listed.into_iter())
        .find_map(|space| space.into_workspace().ok().filter(|w| w.id == workspace.id))
        .unwrap();
    found.agent_state.is_none()
        && !found.space_state.runs()
        && found.coordinator_state == Some(AgentState::Working)
}

async fn report(manager: &Manager, workspace: &Workspace, state: AgentState) {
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
async fn a_child_lists_as_its_coordinators_work_once_its_agent_is_discarded() {
    let (root, manager) = manager().await;
    let (parent, child) = split_child(&manager, root.path()).await;
    report(&manager, &parent, AgentState::Working).await;
    finish(&manager, start_agent(&manager, &child).await).await;
    save_last_session(&manager, &child.id).await;
    assert!(!parent_working(&manager, &child).await);
    // The daemon keeps the child's stopped agent across restarts.
    let reopened: Arc<Manager> = Manager::open(
        manager.paths.clone(),
        Default::default(),
        crate::daemon::Workers::Fake,
    )
    .await
    .unwrap();
    assert!(!parent_working(&reopened, &child).await);
    discard_agent(&manager, &child.id).await;
    assert!(parent_working(&manager, &child).await);
}

#[tokio::test]
async fn idle_cleanup_keeps_a_child_without_an_agent_while_its_coordinator_runs() {
    let (root, manager) = manager().await;
    let (parent, child) = split_child(&manager, root.path()).await;
    assert_eq!(kept(&manager, &child).await, None);
    // In any turn state, since its subagents may work on past its turn.
    let started = start_agent(&manager, &parent).await;
    (manager.agents)
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&parent.id),
            AgentState::Idle,
            Some(started.plan.id.clone()),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        kept(&manager, &child).await,
        Some(CleanupReason::ParentAgentRunning)
    );
    finish(&manager, started).await;
    assert_eq!(kept(&manager, &child).await, None);
}

#[tokio::test]
async fn idle_cleanup_keeps_a_child_whose_agent_was_discarded_while_its_coordinator_runs() {
    let (root, manager) = manager().await;
    let (parent, child) = split_child(&manager, root.path()).await;
    let _parent_agent = start_agent(&manager, &parent).await;
    finish(&manager, start_agent(&manager, &child).await).await;
    save_last_session(&manager, &child.id).await;
    assert_eq!(kept(&manager, &child).await, None);
    discard_agent(&manager, &child.id).await;
    assert_eq!(
        kept(&manager, &child).await,
        Some(CleanupReason::ParentAgentRunning)
    );
}

#[tokio::test]
async fn idle_cleanup_keeps_a_child_without_an_agent_while_its_chat_runs() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    // Not this test's own process, whose children the other tests start.
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.into(),
            "child".into(),
            None,
            Default::default(),
            Some(chat.id.clone()),
        )
        .await
        .unwrap();
    assert_eq!(
        kept(&manager, &child).await,
        Some(CleanupReason::ParentAgentRunning)
    );
    manager.agents.end_executions(&*manager, &chat.id).await;
    assert_eq!(kept(&manager, &child).await, None);
}

#[tokio::test]
async fn idle_cleanup_keeps_a_child_while_its_chat_becomes_a_workspace() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat =
        crate::daemon::test_support::chat(&manager, "lead", "worker", Some(&repo), None).await;
    let child = manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.into(),
            "child".into(),
            None,
            Default::default(),
            Some(chat.id.clone()),
        )
        .await
        .unwrap();
    let converting = crate::daemon::conversions::Converting {
        chat: chat.clone(),
        mode: crate::config::modes::ModeName::DEFAULT,
        carrying: Default::default(),
    };

    // Its agent runs on where it ran until it is handed over.
    manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "fix-login".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();

    assert_eq!(
        kept(&manager, &child).await,
        Some(CleanupReason::ParentAgentRunning)
    );
    // The hand-over stops it before the workspace's own agent starts, and
    // the end of its restart there forgets the conversion.
    manager.agents.end_executions(&*manager, &chat.id).await;
    let id = chat.id.clone();
    (manager.store)
        .write(move |tx| {
            drop(crate::daemon::conversions::record::relocated_chat(
                tx, &id, None, None,
            )?);
            crate::daemon::conversions::pending::forget(tx, &id)
        })
        .await
        .unwrap();
    assert_eq!(kept(&manager, &child).await, None);
}

#[tokio::test]
async fn idle_cleanup_keeps_a_chat_whose_agent_was_discarded_while_its_coordinator_runs() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let chat =
        crate::daemon::test_support::chat(&manager, "notes", "chat", Some(&repo), Some(&parent.id))
            .await;
    let started = start_agent(&manager, &parent).await;
    let chat_kept = async || {
        (manager
            .spaces
            .cleanup_candidacy(&*manager, &chat.id)
            .await
            .unwrap())
        .err()
    };
    // Its own agent does its work while it runs or is saved, and the
    // coordinator's once it was discarded.
    assert_eq!(chat_kept().await, Some(CleanupReason::AgentRunning));
    manager.agents.end_executions(&*manager, &chat.id).await;
    save_last_session(&manager, &chat.id).await;
    assert_eq!(chat_kept().await, None);
    discard_agent(&manager, &chat.id).await;
    assert_eq!(chat_kept().await, Some(CleanupReason::ParentAgentRunning));
    finish(&manager, started).await;
    assert_eq!(chat_kept().await, None);
}

#[tokio::test]
async fn a_blocked_child_tells_its_coordinator_rather_than_the_user() {
    use crate::daemon::notifications::AlertKind;
    use shoal_protocol::progress::ProgressChange;
    let (root, manager) = manager().await;
    let (parent, child) = split_child(&manager, root.path()).await;
    let started = start_agent(&manager, &parent).await;
    // The child's own agent records what blocks it.
    let reporting = start_agent(&manager, &child).await;
    let add = ProgressChange::AddBlocker {
        blocker: shoal_protocol::progress::Blocker::Pr(
            "https://github.com/team/app/pull/8".parse().unwrap(),
        ),
        step: None,
        reason: "Needs the API".into(),
        issue: None,
    };
    manager
        .spaces
        .set_progress(&*manager, &SpaceSelector::id(&child.id), add)
        .await
        .unwrap();

    let messages = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert!(
        messages
            .iter()
            .any(|message| message.message.contains("is blocked by PR")),
        "{messages:?}"
    );
    let notifications = manager.notifications.list(false, 20).await.unwrap();
    assert!(
        !notifications
            .iter()
            .any(|notification| notification.kind == AlertKind::SpaceBlocked)
    );
    finish(&manager, reporting).await;
    finish(&manager, started).await;
}

#[tokio::test]
async fn an_item_finds_a_child_as_its_coordinators_work() {
    let (root, manager) = manager().await;
    let (parent, child) = split_child(&manager, root.path()).await;
    report(&manager, &parent, AgentState::Working).await;
    let id = child.id.clone();
    (manager.store)
        .write(move |db| {
            let issue = "https://github.com/owner/repo/issues/7";
            let opened = (
                shoal_protocol::model::Relation::Opened,
                shoal_forge_types::items::link::LinkKind::Issue,
                issue,
            );
            let now = shoal_protocol::time::UnixTime::now();
            shoal_links::records::items::record(db, &id, opened, None, now)
        })
        .await
        .unwrap();
    let target = shoal_protocol::model::SpaceTarget::Item {
        kind: shoal_forge_types::items::link::LinkKind::Issue,
        input: "7".parse().unwrap(),
    };

    let found = (manager
        .spaces
        .find_spaces(&*manager, Caller::root(), &target))
    .await
    .unwrap();

    let states: Vec<_> = (found.spaces.iter()).map(|space| space.state).collect();
    assert_eq!(
        states,
        [shoal_protocol::list_status::ListStatus::ParentWorking]
    );
}
