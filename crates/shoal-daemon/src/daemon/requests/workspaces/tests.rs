use crate::daemon::{
    answer::Answer,
    scope::Caller,
    test_support::{manager, repository},
};
use crate::protocol::{Body, CreationOptions, WorkspaceMethod};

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
