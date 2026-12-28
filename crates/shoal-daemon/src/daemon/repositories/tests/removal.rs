use crate::daemon::test_support;
use crate::daemon::workspace::creation::WorkspaceSource;
use crate::state::WorkspaceState;
use shoal_core::test_support::stalls::guard;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn removal_waits_for_queued_workspace_creation() {
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();

    let gate = manager.gates.lock_git(&repo.id).await;
    let creating_manager = manager.clone();
    let creating_repo = repo.clone();
    let mut creating = Box::pin(async move {
        let git = creating_manager.gates.lock_git(&creating_repo.id).await;
        creating_manager
            .spaces
            .create_branch_workspace(
                &*creating_manager,
                &creating_repo,
                "racing".into(),
                "racing".into(),
                WorkspaceSource::New { base: None },
                Default::default(),
                git,
            )
            .await
    });
    test_support::assert_pending(&mut creating).await;

    // Shared caches and temporary directories go with the repository directory.
    let caches = std::collections::BTreeMap::from([(
        "go".to_owned(),
        crate::config::repo::Cache::default(),
    )]);
    crate::caches::directories(&repo, &caches, None).unwrap();
    crate::tmp_dirs::directory(&repo, &SpaceId::from("chat-id")).unwrap();
    let mut removing = Box::pin(manager.repositories.remove(
        &*manager,
        &repo.id,
        shoal_repositories::ForeignWorktrees::Refuse,
    ));
    test_support::assert_pending(&mut removing).await;
    drop(gate);

    let workspace = creating.await.unwrap();
    let removal = removing.await.unwrap();
    assert_eq!(removal.workspaces_removed, 1);
    assert!(!workspace.path.exists());
    assert!(manager.repositories.list().is_empty());
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    assert!(!repo.path.exists());
    assert!(!repo.workspaces_dir.exists());
}

#[tokio::test]
async fn removal_takes_a_workspace_its_preparation_has_yet_to_create() {
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let new = crate::daemon::workspace::NewWorkspace {
        pending: true,
        ..Default::default()
    };
    let workspace = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "racing".into(), None, new)
        .await
        .unwrap();
    assert_eq!(workspace.state, WorkspaceState::Preparing);

    let removal = manager
        .repositories
        .remove(
            &*manager,
            &repo.id,
            shoal_repositories::ForeignWorktrees::Refuse,
        )
        .await
        .unwrap();
    assert_eq!(removal.workspaces_removed, 1);
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    assert!(!repo.path.exists());
    // The preparation, which waited for the removal, finds nothing to create.
    let selector = SpaceSelector::id(&workspace.id);
    assert!(
        manager
            .spaces
            .create_pending_worktree(&*manager, &selector, None)
            .await
            .is_err()
    );
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn removal_takes_a_child_being_prepared_below_a_parent_listed_first() {
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .spaces
        .create_workspace_with(
            &*manager,
            &repo.id,
            "a-parent".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let new = crate::daemon::workspace::NewWorkspace {
        pending: true,
        parent: parent.id.clone(),
        ..Default::default()
    };
    let child = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "b-child".into(), None, new)
        .await
        .unwrap();
    assert_eq!(child.state, WorkspaceState::Preparing);

    let removal = manager
        .repositories
        .remove(
            &*manager,
            &repo.id,
            shoal_repositories::ForeignWorktrees::Refuse,
        )
        .await
        .unwrap();
    assert_eq!(removal.workspaces_removed, 2);
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    assert!(!parent.path.exists());
    assert!(!repo.path.exists());
}

#[tokio::test]
async fn removal_takes_a_chat_in_the_checkout_with_the_workspace_below_it() {
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let below_chat = crate::daemon::workspace::NewWorkspace {
        parent: chat.id.clone(),
        ..Default::default()
    };
    let child = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "child".into(), None, below_chat)
        .await
        .unwrap();

    let removal = manager
        .repositories
        .remove(
            &*manager,
            &repo.id,
            shoal_repositories::ForeignWorktrees::Refuse,
        )
        .await
        .unwrap();
    assert_eq!(removal.workspaces_removed, 1);
    assert!(manager.spaces.chats().await.unwrap().is_empty());
    // The removal journals each space, so a request for it names the
    // repository it went with.
    let repository = format!("removed with its repository {}", repo.id);
    for id in [&chat.id, &child.id] {
        let refused = manager
            .spaces
            .space_by_id(id)
            .await
            .unwrap_err()
            .to_string();
        assert!(refused.contains(&repository), "{refused}");
    }
}

#[tokio::test]
async fn an_interrupted_removal_refuses_new_work_and_a_replacement_then_finishes() {
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let identity = shoal_daemon_base::ownership::paths::real_directory_identity(&repo.path)
        .unwrap()
        .expect("the checkout exists");
    (manager
        .repositories
        .begin_deleting_files(&repo.id, &identity))
    .await
    .unwrap();

    let available = manager.repositories.ensure_available(&repo.id).await;
    assert!(available.is_err(), "a removal under way takes no new work");

    let saved = root.path().join("original-directory");
    std::fs::rename(&repo.path, &saved).unwrap();
    std::fs::create_dir(&repo.path).unwrap();
    std::fs::write(repo.path.join("keep"), "replacement").unwrap();
    let removed = manager
        .repositories
        .remove(
            &*manager,
            &repo.id,
            shoal_repositories::ForeignWorktrees::Refuse,
        )
        .await;
    assert!(
        removed.is_err(),
        "a removal leaves a replaced checkout alone"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path.join("keep")).unwrap(),
        "replacement"
    );

    std::fs::remove_dir_all(&repo.path).unwrap();
    std::fs::rename(&saved, &repo.path).unwrap();
    manager.repositories.resume_removals(&*manager).await;
    assert!(manager.repositories.list().is_empty());
    assert!(!repo.path.exists());
}

#[tokio::test]
async fn repository_removal_waits_for_creation_in_a_failed_workspace() -> anyhow::Result<()> {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await?;
    manager
        .spaces
        .set_state(&workspace.id, WorkspaceState::Failed, None)
        .await?;
    let creation = manager
        .claims
        .try_take(Wanted::exclusive(
            ClaimKind::Creation,
            [&workspace.repository.worktree.id],
        ))
        .await?
        .ok_or_else(|| anyhow::anyhow!("creation was already claimed"))?;
    let removing = manager.repositories.remove(
        &*manager,
        &repo.id,
        shoal_repositories::ForeignWorktrees::Refuse,
    );
    tokio::pin!(removing);
    tokio::select! {
        result = &mut removing => anyhow::bail!("repository removal passed active creation: {result:?}"),
        _ = manager.claims.refused.notified() => {}
    }
    assert!(workspace.path.exists());
    let seed = manager
        .gates
        .try_lock_git(workspace.repository_id())
        .expect("the seed build must be able to check out while creation is active");
    drop(seed);
    assert!(
        manager.repositories.pause_idle_seed(&repo).is_some(),
        "repository removal must resume builds while waiting for creation"
    );
    creation.release().await?;
    let removed = guard("the repository's removal", removing).await?;
    assert_eq!(removed.workspaces_removed, 1);
    assert!(!workspace.path.exists());
    Ok(())
}

#[tokio::test]
async fn repository_removal_waits_for_creation_of_a_held_worktree() -> anyhow::Result<()> {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await?;
    let options = crate::protocol::CreationOptions {
        skip_setup: true,
        ..Default::default()
    };
    let selector = shoal_protocol::space_names::SpaceSelector::id(&workspace.id);
    let added = shoal_spaces::workspace::added::AddedWorktree {
        repository: None,
        sent_from: None,
        linked_from: None,
        start: crate::protocol::WorktreeStart::Branch {
            branch: Some("second".into()),
            base: None,
        },
        path: None,
        git_profile: None,
        issue: None,
        options,
    };
    let caller = crate::daemon::scope::Caller::root();
    let held = (manager.spaces)
        .add_worktree_for(&manager.daemon(), Some(&selector), added, None, caller)
        .await?
        .workspace;
    let creation = manager
        .claims
        .try_take(Wanted::exclusive(
            ClaimKind::Creation,
            [&held.repository.worktree.id],
        ))
        .await?
        .ok_or_else(|| anyhow::anyhow!("creation was already claimed"))?;
    let held_path = std::fs::canonicalize(&held.path)?;
    let removing = manager.repositories.remove(
        &*manager,
        &repo.id,
        shoal_repositories::ForeignWorktrees::Refuse,
    );
    tokio::pin!(removing);
    tokio::select! {
        result = &mut removing => anyhow::bail!("repository removal passed a held worktree's creation: {result:?}"),
        _ = guard("a refused claim", manager.claims.refused.notified()) => {}
    }
    creation.release().await?;
    let removed = guard("the repository's removal", removing).await?;
    assert_eq!(removed.workspaces_removed, 1, "{removed:?}");
    assert!(removed.workspace_paths.contains(&held_path), "{removed:?}");
    assert!(!held.path.exists());
    Ok(())
}
