use crate::daemon::{
    answer::Answer,
    scope::Caller,
    test_support::{manager, repository},
};
use crate::protocol::{Body, CreationOptions, WorkspaceMethod, WorktreeStart};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_request_is_sent_from_the_repository_its_directory_lies_in_and_none_outside() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let outside = tempfile::tempdir().unwrap();

    let inside = Some(checkout.join("src"));
    let found = super::directory_repository(&manager, Caller::root(), inside).await;
    assert_eq!(found.unwrap(), Some(registered.id));
    let elsewhere = Some(outside.path().to_owned());
    let found = super::directory_repository(&manager, Caller::root(), elsewhere).await;
    assert_eq!(found.unwrap(), None);
}

#[tokio::test]
async fn an_adopted_worktree_is_linked_from_the_repository_it_belongs_to() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let linked = root.path().join("linked");
    let arguments = ["worktree", "add", "-b", "linked", linked.to_str().unwrap()];
    shoal_core::test_support::git(&checkout, &arguments);

    let adopting = WorktreeStart::Adopt(linked);
    let found = super::linked_repository(&manager, Caller::root(), &adopting).await;
    assert_eq!(found.unwrap(), Some(registered.id));
    let branch = WorktreeStart::Branch {
        branch: None,
        base: None,
    };
    let found = super::linked_repository(&manager, Caller::root(), &branch).await;
    assert_eq!(found.unwrap(), None);
}

#[tokio::test]
async fn a_worktree_added_without_a_space_is_the_callers_own() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&registered.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let caller = Caller::of_space(workspace.id.clone());
    let added = WorkspaceMethod::AddWorktree {
        space: None,
        repository: None,
        directory: None,
        start: crate::protocol::WorktreeStart::Branch {
            branch: Some("second".into()),
            base: None,
        },
        path: None,
        git_profile: None,
        issue: None,
        claim: Default::default(),
        options: CreationOptions {
            skip_setup: true,
            ..Default::default()
        },
        env: None,
    };

    let answer = super::handle(&manager, added, &caller, None).await.unwrap();

    let Answer::Body(Body::WorkspaceStarted(started)) = answer else {
        panic!("the worktree was not added");
    };
    assert_eq!(started.workspace.id, workspace.id);
    assert_ne!(
        started.workspace.repository.worktree.id,
        workspace.repository.worktree.id
    );
}

/// A request that adds a worktree starting as `start` for the caller's own
/// space, without setup.
fn adding(start: WorktreeStart) -> WorkspaceMethod {
    WorkspaceMethod::AddWorktree {
        space: None,
        repository: None,
        directory: None,
        start,
        path: None,
        git_profile: None,
        issue: None,
        claim: Default::default(),
        options: CreationOptions {
            skip_setup: true,
            ..Default::default()
        },
        env: None,
    }
}

#[tokio::test]
async fn a_scoped_space_copies_only_workspaces_its_scope_reaches() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let own = (manager.create_workspace(&registered.id, "own".into(), None, None, None))
        .await
        .unwrap();
    let other = (manager.create_workspace(&registered.id, "other".into(), None, None, None))
        .await
        .unwrap();
    let token = (manager.spaces)
        .issue_scope(&SpaceSelector::id(&own.id))
        .await
        .unwrap();
    let mut copying = adding(WorktreeStart::Copy {
        source: crate::protocol::CopySource {
            workspace: SpaceSelector::id(&other.id),
            checkpoint: None,
        },
        branch: None,
    });

    let refused = crate::daemon::scope::authorize(&manager, Some(&token), &mut copying).await;

    let refused = format!("{:#}", refused.unwrap_err());
    assert!(
        refused.contains("copy only their own workspace"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_scoped_space_asks_approval_to_adopt_or_copy_a_linked_worktree() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let own = (manager.create_workspace(&registered.id, "own".into(), None, None, None))
        .await
        .unwrap();
    let linked = root.path().join("linked");
    let arguments = ["worktree", "add", "-b", "linked", linked.to_str().unwrap()];
    shoal_core::test_support::git(&checkout, &arguments);
    let token = (manager.spaces)
        .issue_scope(&SpaceSelector::id(&own.id))
        .await
        .unwrap();
    let copying = WorktreeStart::CopyLinked {
        path: linked.clone(),
        branch: None,
    };

    for start in [WorktreeStart::Adopt(linked), copying] {
        let mut method = adding(start);
        let refused = crate::daemon::scope::authorize(&manager, Some(&token), &mut method).await;
        let refused = format!("{:#}", refused.unwrap_err());
        assert!(refused.contains("approval"), "{refused}");
    }
}

#[tokio::test]
async fn an_adoption_is_authorized_in_the_repository_the_worktree_goes_in() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let other = repository(root.path(), "other");
    let other = (manager.repositories)
        .register(other.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let linked = root.path().join("linked");
    let arguments = ["worktree", "add", "-b", "linked", linked.to_str().unwrap()];
    shoal_core::test_support::git(&checkout, &arguments);
    let adopting = adding(WorktreeStart::Adopt(linked.clone()));
    let mut named = adding(WorktreeStart::Adopt(linked));
    if let WorkspaceMethod::AddWorktree { repository, .. } = &mut named {
        repository.replace(other.id.clone().into());
    }

    let found = super::target_repository(&manager, Caller::root(), &adopting).await;
    assert_eq!(found.unwrap(), Some(registered.id));
    let found = super::target_repository(&manager, Caller::root(), &named).await;
    assert_eq!(found.unwrap(), Some(other.id));
}
