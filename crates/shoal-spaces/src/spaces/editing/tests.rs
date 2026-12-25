use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_refs::BranchName;

#[tokio::test]
async fn a_name_is_cleaned_up_kept_on_the_record_and_returned_with_the_previous_one() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let selector = shoal_protocol::space_names::SpaceSelector::id(&workspace.id);

    let renamed = manager
        .spaces
        .rename_space(
            &selector,
            &"  Plan:  summary with shoal done ".to_owned().into(),
        )
        .await
        .unwrap();
    let Some(renamed_workspace) = renamed.space.to_workspace() else {
        panic!("renamed a chat");
    };
    assert_eq!(renamed_workspace.name, "Plan: summary with shoal done");
    assert_eq!(renamed.previous_name.unwrap(), "topic");
    assert_eq!(renamed_workspace.path, workspace.path);
    assert_eq!(
        renamed_workspace.branch().map(BranchName::as_str),
        Some("topic")
    );
    assert_eq!(
        manager.spaces.workspace(&selector).await.unwrap().name,
        "Plan: summary with shoal done"
    );

    for name in ["   ", "two\nlines", &"x".repeat(41)] {
        let refused = manager
            .spaces
            .rename_space(&selector, &name.to_owned().into())
            .await;
        assert!(refused.is_err(), "{name:?}");
    }
    assert_eq!(
        manager.spaces.workspace(&selector).await.unwrap().name,
        "Plan: summary with shoal done"
    );
}

#[tokio::test]
async fn a_request_cannot_create_a_space_under_a_name_no_one_could_set() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    for name in ["   ", "two\nlines", "a\u{202e}b", &"x".repeat(41)] {
        let options = crate::protocol::CreationOptions {
            name: Some(name.to_owned().into()),
            ..Default::default()
        };
        let new = crate::workspace::NewWorkspace {
            options,
            ..Default::default()
        };
        let created =
            (manager.spaces).create_workspace_with(&*manager, &repo.id, "topic".into(), None, new);
        assert!(created.await.is_err(), "{name:?}");
        let chat = crate::chats::NewSpaceRecord {
            pooled: None,
            disposable: false,
            priority: None,
            narrowing: Default::default(),
            mode: "chat".into(),
            name: name.to_owned().into(),
            agent: "claude".into(),
            origin: None,
            parent: shoal_ids::space_ids::SpaceId::root(),
        };
        let recorded = (manager.spaces).record_space_without_worktree(
            &*manager,
            Some(repo.id.clone().into()),
            chat,
        );
        assert!(recorded.await.is_err(), "{name:?}");
    }
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
}

#[tokio::test]
async fn only_a_request_that_changes_the_name_relabels_the_session_and_places() {
    use shoal_protocol::{priority::Priority, protocol::SpaceChange, space_names::SpaceSelector};
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let root = crate::scope::Caller::root();
    let changes = [
        SpaceChange::priority(Priority::LOW),
        SpaceChange::name("topic".into()),
        SpaceChange::name("Review".into()),
    ];
    for change in changes {
        let set = manager.spaces.set_space(&*manager, root, &selector, change);
        set.await.unwrap();
    }
    assert_eq!(
        *manager.relabelled_sessions.lock().unwrap(),
        [(workspace.id.clone(), "Review".into())]
    );
    assert_eq!(
        *manager.relabelled_places.lock().unwrap(),
        [(workspace.id.clone(), "topic".into())]
    );
}

#[tokio::test]
async fn workspace_labels_survive_edits_and_a_reserved_name_refuses_the_whole_change()
-> anyhow::Result<()> {
    use shoal_protocol::{
        labels::{Change, Labels},
        protocol::SpaceChange,
        space_names::SpaceSelector,
    };
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await?;
    let new = crate::workspace::NewWorkspace {
        options: crate::protocol::CreationOptions {
            labels: Labels::from(["gpu=amd".into()]),
            ..Default::default()
        },
        ..Default::default()
    };
    let workspace = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "topic".into(), None, new)
        .await?;
    let selector = SpaceSelector::id(&workspace.id);
    let edit = |name: &str| {
        let change = SpaceChange {
            labels: Change {
                add: Labels::from([name.into()]),
                remove: Labels::from(["gpu".into()]),
            },
            ..Default::default()
        };
        manager
            .spaces
            .set_space(&*manager, crate::scope::Caller::root(), &selector, change)
    };
    edit("gpu=nvidia").await?;
    edit("idle").await.unwrap_err();
    let stored = manager.spaces.workspace(&selector).await?;
    assert_eq!(
        stored.labels,
        Labels::from(["gpu=amd".into(), "gpu=nvidia".into()])
    );
    Ok(())
}
