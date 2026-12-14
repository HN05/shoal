use crate::daemon::agent_service::tests::queue::{
    add, create, launch_in, limit_globally, register,
};
use crate::daemon::scope::Access;
use crate::{
    daemon::{Manager, chats::NewSpaceRecord, notifications::AlertKind, test_support::manager},
    model::{QueueEntry, Repository},
    removal::{InspectionPolicy, UnsavedWork},
    state::QueueState,
};
use shoal_protocol::{protocol::RetryStart, space_names::SpaceSelector};
use shoal_selectors::Selector;

/// The entries of the queue with their state.
async fn states(manager: &Manager) -> Vec<(String, QueueState)> {
    (manager
        .agents
        .queue_entries(manager)
        .await
        .unwrap()
        .into_iter())
    .map(|entry| (entry.name.to_string(), entry.state))
    .collect()
}

/// The admitted launch of an agent in a new workspace `name`, failed
/// with `error`.
async fn failed_workspace_launch(manager: &Manager, repo: &Repository, name: &str) -> QueueEntry {
    let entry = add(manager, repo, name).await.entry.unwrap();
    assert_eq!(entry.state, QueueState::Starting);
    (manager
        .agents
        .fail_queue_entry(manager, &entry.id, "the place did not open"))
    .await
    .unwrap();
    entry
}

/// A launch whose start fails stays on its workspace as a failed entry
/// with its error, which admission passes over, and its starter hears of
/// it with what starts it again and what removes the workspace.
#[tokio::test]
async fn a_failed_launch_stays_on_its_space_with_its_error() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let entry = failed_workspace_launch(&manager, &repo, "work").await;

    manager.agents.dispatch_queue(&*manager).await.unwrap();
    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    let [failed] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    assert_eq!((&failed.id, failed.state), (&entry.id, QueueState::Failed));
    assert_eq!(failed.error.as_deref(), Some("the place did not open"));
    assert_eq!(failed.space(), entry.space());
    // It holds no slot.
    let next = add(&manager, &repo, "next").await.entry.unwrap();
    assert_eq!(next.state, QueueState::Starting);
    let workspace = manager
        .spaces
        .workspace_by_id(entry.space().unwrap())
        .await
        .unwrap();
    let notifications = manager.notifications.list(true, 10).await.unwrap();
    let told = (notifications.iter())
        .find(|notification| notification.kind == AlertKind::StartFailed)
        .unwrap();
    let number = workspace.number;
    assert!(
        told.message.contains(&format!(
            "`shoal resume {number}`",
            number = Selector::from(number)
        )),
        "{}",
        told.message
    );
    assert!(
        told.message.contains(&format!(
            "`shoal rm {number}`",
            number = Selector::from(number)
        )),
        "{}",
        told.message
    );
}

/// A new launch in the space replaces its failed one, and removing the
/// space drops it.
#[tokio::test]
async fn a_new_launch_or_the_spaces_removal_ends_its_failed_launch() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 2);
    let replaced = failed_workspace_launch(&manager, &repo, "replaced").await;
    let workspace = manager
        .spaces
        .workspace_by_id(replaced.space().unwrap())
        .await
        .unwrap();
    manager
        .agents
        .queue_add(&*manager, launch_in(&workspace, false))
        .await
        .unwrap();
    assert_eq!(
        states(&manager).await,
        [("replaced".to_owned(), QueueState::Starting)]
    );

    let removed = failed_workspace_launch(&manager, &repo, "removed").await;
    let selector = SpaceSelector::id(removed.space().unwrap());
    (manager.spaces.remove_selected(
        &*manager,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let names: Vec<_> = states(&manager)
        .await
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["replaced"]);
}

/// A chat whose launch fails stays, with its failed launch, as a workspace
/// does, and restoring it starts its agent from the queue.
#[tokio::test]
async fn a_chats_failed_launch_keeps_the_chat() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let chat = NewSpaceRecord {
        pooled: None,
        disposable: false,
        name: "talk".into(),
        agent: "claude".into(),
        mode: "chat".into(),
        narrowing: Default::default(),
        origin: None,
        parent: shoal_ids::space_ids::SpaceId::root(),
        priority: None,
    };
    let chat =
        manager
            .spaces
            .record_space_without_worktree(&*manager, Some((&repo.id).into()), chat);
    let chat = chat.await.unwrap();
    let launch = crate::protocol::operations::QueuedLaunch::new("claude".into());
    let request =
        shoal_agents::queue::agents::queued_agent_request(&chat, launch, None, &Default::default());
    let entry = manager
        .agents
        .queue_add(&*manager, request)
        .await
        .unwrap()
        .entry
        .unwrap();

    (manager
        .agents
        .fail_queue_entry(&*manager, &entry.id, "the place did not open"))
    .await
    .unwrap();

    assert!(
        manager
            .spaces
            .find_space(&chat.id)
            .await
            .unwrap()
            .is_some_and(|space| space.worktree().is_none())
    );
    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    let [failed] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    assert_eq!(failed.space(), Some(&chat.id));
    assert_eq!(failed.state, QueueState::Failed);
    let retried = manager
        .agents
        .retry_failed_launch(&*manager, &entry.id, RetryStart::Queued)
        .await
        .unwrap();
    assert_eq!(retried.space(), Some(&chat.id));
}

/// The permissions a restore gives its launches change together: a failed
/// launch gone since refuses the change, and the launch waiting for a
/// failed setup beside it keeps what it had.
#[tokio::test]
async fn a_permission_change_refused_for_one_launch_changes_none() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let child = create(&manager, &repo, "child").await;
    let failed = crate::state::WorkspaceState::Failed;
    (manager
        .spaces
        .set_state(&child.id, failed, Some("setup failed".into())))
    .await
    .unwrap();
    let waiting = manager
        .agents
        .queue_add(&*manager, launch_in(&child, false))
        .await
        .unwrap();
    let waiting = waiting.entry.unwrap();
    let given = crate::config::permissions::PermissionChange::assigned("merge=direct")
        .unwrap()
        .set;

    let changed = manager.agents.give_launches(
        vec![(waiting.id.clone(), given)],
        vec![("gone".into(), given)],
    );

    assert!(changed.await.is_err());
    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    let kept = entries.iter().find(|entry| entry.id == waiting.id).unwrap();
    assert!(kept.narrowing.is_empty());
}

/// A coordinator changes the permissions of the failed launch of a chat
/// below it, as of a workspace's.
#[tokio::test]
async fn a_coordinator_changes_the_permissions_of_a_failed_chat_below_it() {
    use crate::daemon::scope::Scoped as _;
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let parent = crate::daemon::test_support::chat(&manager, "parent", "chat", Some(&repo), None);
    let parent = parent.await;
    let child = NewSpaceRecord {
        pooled: None,
        disposable: false,
        name: "child".into(),
        agent: "claude".into(),
        mode: "chat".into(),
        narrowing: Default::default(),
        origin: None,
        parent: parent.id.clone(),
        priority: None,
    };
    let child =
        manager
            .spaces
            .record_space_without_worktree(&*manager, Some((&repo.id).into()), child);
    let child = child.await.unwrap();
    let caller = crate::daemon::scope::Caller {
        space_id: parent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let mut method = crate::protocol::AssignmentMethod::ChangeStoppedPermissions {
        agents: Vec::new(),
        launches: vec![SpaceSelector::id(&child.id)],
        change: crate::config::permissions::PermissionChange::assigned("merge=propose").unwrap(),
    };

    method.scope(&manager, &caller).await.unwrap();
}

/// A space whose launch failed keeps it in its removal record, so a
/// restore, here or on another machine, shows it failed with its error
/// rather than a space without an agent, queues nothing, and tells the
/// space's coordinator again.
#[tokio::test]
async fn a_restored_space_keeps_its_failed_launch_and_tells_its_coordinator() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let entry = failed_workspace_launch(&manager, &repo, "work").await;
    let space = entry.space().unwrap().clone();
    let selector = SpaceSelector::id(&space);
    (manager.spaces.remove_selected(
        &*manager,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    assert_eq!(states(&manager).await, []);

    (manager.spaces)
        .restore_space(
            &*manager,
            &selector,
            None,
            crate::daemon::scope::Caller::root(),
        )
        .await
        .unwrap();

    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    let [failed] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    assert_eq!(
        (failed.space(), failed.state),
        (Some(&space), QueueState::Failed)
    );
    assert_eq!(failed.error.as_deref(), Some("the place did not open"));
    let notifications = manager.notifications.list(false, 20).await.unwrap();
    let told = (notifications.iter())
        .filter(|notification| notification.kind == AlertKind::StartFailed)
        .count();
    assert_eq!(told, 2, "{notifications:?}");
}
