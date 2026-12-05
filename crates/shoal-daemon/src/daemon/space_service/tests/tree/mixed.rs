//! Trees that mix workspaces and chats: every walk passes spaces of either
//! kind alike.
use crate::daemon::scope::Access;
use crate::daemon::approvals::ApprovalRequestExt;
use crate::{
    daemon::{
        approvals::{ApprovalRequest, Specification, Target},
        Manager,
        test_support::{ProcessGroup, agent_process, manager, repository},
    },
    model::{Space, Workspace},
    removal::{InspectionPolicy, UnsavedWork},
    state::AgentState,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use shoal_protocol::space_names::SpaceSelector;

/// A workspace `root` with an agent, a chat below it running as the
/// returned process, and a workspace `worker` with an agent below the chat.
async fn mixed_tree(
    manager: &std::sync::Arc<Manager>,
    repository_id: &RepositoryId,
) -> (Workspace, Space, Workspace, ProcessGroup) {
    let root = manager
        .create_workspace(repository_id, "root".into(), None, None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repository_id.to_owned().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let process = agent_process(manager, &chat.id).await;
    let (space, parent) = (chat.id.clone(), root.id.clone());
    manager
        .store
        .run(move |db| crate::daemon::tree::set_parent(db, &space, Some(&crate::daemon::tree::Parent::by_id(parent))))
        .await
        .unwrap();
    let worker = manager
        .spaces
        .create_workspace_below(
            &**manager,
            repository_id.to_owned().into(),
            "worker".into(),
            None,
            Default::default(),
            Some(chat.id.clone()),
        )
        .await
        .unwrap();
    for workspace in [&root, &worker] {
        manager
            .agents
            .set_agent_state(
                &**manager,
                &SpaceSelector::id(&workspace.id),
                AgentState::Working,
                None,
                None,
            )
            .await
            .unwrap();
    }
    (root, chat, worker, process)
}

/// Request the secret `secret` for `workspace` and route it, returning
/// its decider.
pub(super) async fn decider(
    manager: &Manager,
    workspace: &Workspace,
    secret: &str,
) -> Option<SpaceId> {
    let requested = manager
        .coordination
        .request_approval(ApprovalRequest::new(
            &workspace.id,
            Target::Secret(secret.into()),
            "default",
            Specification::Secret(shoal_protocol::approvals::SecretSpecification {
                value: shoal_protocol::config::value::Value::Cmd {
                    cmd: vec!["token-source".into()],
                    on: None,
                },
                tools: vec![],
            }),
            Lifetime::Workspace,
            Some("Publish the package"),
        ))
        .await
        .unwrap()
        .unwrap();
    manager
        .coordination
        .notify_approval(manager, &requested)
        .await;
    let routed = manager
        .coordination
        .approval_request(requested.number)
        .await
        .unwrap();
    routed.unwrap().decider
}

/// End `chat`'s agent, `process`, as a stop leaves it to resume.
pub(super) async fn stop_chat(manager: &Manager, chat: &Space, process: ProcessGroup) {
    process.kill();
    manager.agents.end_executions(manager, &chat.id).await;
}

#[tokio::test]
async fn a_chat_below_a_workspace_decides_and_coordinates_for_the_spaces_below_it() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (root, chat, worker, process) = mixed_tree(&manager, &repo.id).await;
    let listed = manager.spaces.workspace_by_id(&worker.id).await.unwrap();
    let parent = listed.parent.unwrap();
    assert_eq!(parent.id, chat.id);
    assert_eq!(parent.worktree, None);
    let children = manager
        .spaces
        .workspace_by_id(&root.id)
        .await
        .unwrap()
        .children;
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].worktree, None);
    assert_eq!(
        manager.spaces.subtree(&root.id).await.unwrap(),
        [root.id.clone(), chat.id.clone(), worker.id.clone()]
    );

    // The nearest space above with an agent decides and coordinates.
    assert_eq!(
        decider(&manager, &worker, "first").await,
        Some(chat.id.clone())
    );
    manager
        .coordination
        .send_alert(
            &*manager,
            Some(&crate::daemon::test_support::caller_in(&SpaceSelector::id(
                &worker.id,
            ))),
            crate::protocol::AlertTarget::Up,
            "first".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let told = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    assert_eq!(
        told.last().unwrap().text(),
        format!("{} worker: first", worker.number)
    );
    // The chat has an agent of its own, so none of the activity below it
    // reaches the workspace above.
    assert!(
        manager
            .spaces
            .delegated_spaces(&*manager, &root.id)
            .await
            .unwrap()
            .is_empty()
    );

    // Stopped, the chat is passed by on the way up, whatever its kind.
    stop_chat(&manager, &chat, process).await;
    assert_eq!(
        decider(&manager, &worker, "second").await,
        Some(root.id.clone())
    );
    manager
        .coordination
        .send_alert(
            &*manager,
            Some(&crate::daemon::test_support::caller_in(&SpaceSelector::id(
                &worker.id,
            ))),
            crate::protocol::AlertTarget::Up,
            "second".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let received = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&root.id))
        .await
        .unwrap();
    assert_eq!(
        received.last().unwrap().text(),
        format!("{} worker: second", worker.number)
    );
    let delegated = manager
        .spaces
        .delegated_spaces(&*manager, &root.id)
        .await
        .unwrap();
    assert_eq!(
        delegated.iter().map(|space| &space.id).collect::<Vec<_>>(),
        [&chat.id]
    );
}

#[tokio::test]
async fn removing_a_workspace_removes_a_chat_below_it_and_what_is_below_that() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (root, chat, worker, process) = mixed_tree(&manager, &repo.id).await;
    stop_chat(&manager, &chat, process).await;
    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&root.id), false)
        .await
        .unwrap();
    let below: Vec<_> = check.children.iter().map(|space| &space.id).collect();
    assert_eq!(below, [&worker.id, &chat.id], "deepest first");

    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&root.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(removed.children, ["worker", "planning"]);
    assert!(manager.spaces.find_space(&chat.id).await.unwrap().is_none());
    for workspace in [&root, &worker] {
        let found = manager.spaces.find_space(&workspace.id).await.unwrap().and_then(|space| space.into_workspace().ok());
        assert!(found.is_none(), "{}", workspace.name);
    }
}

#[tokio::test]
async fn a_space_never_takes_one_above_it_as_its_child() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (root, chat, _, _process) = mixed_tree(&manager, &repo.id).await;
    let assigned = manager
        .spaces
        .assign_parent(&*manager, &root.id, Some(chat.id.clone()))
        .await;
    assert!(assigned.is_err());
    assert!(
        manager
            .spaces
            .workspace_by_id(&root.id)
            .await
            .unwrap()
            .parent
            .is_none()
    );
}

#[tokio::test]
async fn a_chat_opens_workspaces_only_in_its_own_repository() {
    let (temp, manager) = manager().await;
    let mut repos = Vec::new();
    for name in ["repo", "other"] {
        let checkout = repository(temp.path(), name);
        repos.push(
            manager
                .repositories
                .register(checkout.to_str().unwrap().into(), None, None)
                .await
                .unwrap(),
        );
    }
    let chat = manager
        .start_chat(
            repos[0].id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let created = manager
        .spaces
        .create_workspace_below(
            &*manager,
            repos[1].id.clone().into(),
            "foreign".into(),
            None,
            Default::default(),
            Some(chat.id.clone()),
        )
        .await;
    assert!(created.is_err());
    // Refused before anything was created.
    assert!(
        manager
            .spaces
            .workspace(&manager.named("foreign").await)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn removing_a_workspace_keeps_its_readers_and_ends_their_reading() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let host = manager
        .create_workspace(&repo.id, "host".into(), None, None, None)
        .await
        .unwrap();
    let reader = manager
        .start_reader(
            &SpaceSelector::id(&host.id),
            "watching".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let _process = agent_process(&manager, &reader.id).await;

    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&host.id), false)
        .await
        .unwrap();
    assert!(check.children.is_empty(), "{:?}", check.children);
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&host.id),
            UnsavedWork::confirming(&check),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(removed.children.is_empty());
    let reader = manager.spaces.space_by_id(&reader.id).await.unwrap();
    assert!(reader.space_state.runs());
    assert!(reader.reads.is_empty(), "{:?}", reader.reads);
}

#[tokio::test]
async fn a_scoped_chat_starts_readers_only_of_the_worktrees_of_its_tree() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (root, chat, worker, _process) = mixed_tree(&manager, &repo.id).await;
    let caller = crate::daemon::scope::Caller {
        space_id: chat.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
    };
    (manager.agents.executions())
        .issue_scope("scope".into(), caller.clone())
        .await;
    let launch = |workspace: &Workspace| shoal_protocol::launches::Launch {
        reads: vec![SpaceSelector::id(&workspace.id)],
        mode: Some("chat".into()),
        name: Some("auditing".into()),
        agent: Some("claude".into()),
        ..Default::default()
    };
    let start = |workspace: &Workspace| crate::protocol::LaunchMethod::Launch {
        launch: Box::new(launch(workspace)),
    };
    // The workspace above the chat is outside its tree...
    let authorized =
        crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut start(&root)).await;
    assert!(authorized.is_err());
    // ...and the one below it is not.
    crate::daemon::scope::authorize(&manager, Some(&"scope".into()), &mut start(&worker))
        .await
        .unwrap();
    // The start refuses the outside one itself, whatever its scope check
    // let pass, before it records the reader.
    let refused = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch(&root),
            shoal_protocol::launches::LaunchSource::Manual,
            &caller,
        )
        .await
        .and_then(shoal_protocol::protocol::LaunchAnswer::launched);
    let refused = format!("{:#}", refused.expect_err("read a worktree outside its tree"));
    assert!(refused.contains(root.id.as_str()) || refused.contains("root"), "{refused}");
    assert!(manager.spaces.readers(&root.id).await.unwrap().is_empty());
    let root_caller = crate::daemon::scope::Caller::root();
    let spaces = (manager.spaces.listed_spaces(&*manager, root_caller)).await.unwrap();
    assert!(!spaces.iter().any(|space| space.name.as_str() == "auditing"));
}

#[tokio::test]
async fn a_scoped_process_restarts_only_the_chats_below_its_space() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let (root, chat, worker, _process) = mixed_tree(&manager, &repo.id).await;
    for (caller, allowed) in [(&root.id, true), (&chat.id, false), (&worker.id, false)] {
        let token = shoal_protocol::scope_tokens::ScopeToken::from(caller.as_str());
        let space_id = caller.clone();
        let scope = crate::daemon::scope::Caller {
            space_id,
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
        };
        manager
            .agents
            .executions()
            .issue_scope(token.clone(), scope)
            .await;
        let mut restart = crate::protocol::AgentMethod::RestartAgent {
            space: shoal_protocol::space_names::SpaceSelector::id(&chat.id),
            restart: Default::default(),
        };
        let authorized = crate::daemon::scope::authorize(&manager, Some(&token), &mut restart);
        assert_eq!(authorized.await.is_ok(), allowed, "{caller}");
    }
}
