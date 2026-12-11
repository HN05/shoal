use crate::daemon::scope::Caller;
use crate::forge::items::create::PullOptions;
use crate::{
    daemon::test_support::{manager, repository},
    state::WorkspaceState,
};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn reverts_keep_the_reverted_base_and_skip_workspaces_being_removed() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let elsewhere = PullOptions {
        base: Some("release".into()),
        ..PullOptions::default()
    };
    let error = manager
        .links
        .revert_pull(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Some("7".parse().unwrap()),
            elsewhere,
            Caller::root(),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("base branch"), "{error:#}");

    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Removing)
        .await
        .unwrap();
    // Refused before the forge is consulted: the repository has no origin.
    let error = manager
        .links
        .revert_pull(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Some("7".parse().unwrap()),
            PullOptions::default(),
            Caller::root(),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("cannot accept a PR"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_chat_reverts_from_its_repositorys_checkout() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    // The chat reaches its checkout's forge, which this repository lacks,
    // rather than being refused as no workspace.
    let reverted = manager
        .links
        .revert_pull(
            &*manager,
            &SpaceSelector::id(&chat.id),
            Some("7".parse().unwrap()),
            PullOptions::default(),
            Caller::root(),
        )
        .await;
    let started = manager
        .links
        .start_revert(
            &*manager,
            &SpaceSelector::id(&chat.id),
            (Some("7".parse().unwrap()), PullOptions::default()),
            None,
            Caller::root(),
        )
        .await;
    for error in [reverted.unwrap_err(), started.unwrap_err()] {
        assert!(
            format!("{error:#}").contains("need an origin remote"),
            "{error:#}"
        );
    }
}
