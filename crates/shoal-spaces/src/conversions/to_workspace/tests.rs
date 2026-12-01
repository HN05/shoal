use crate::conversions::to_workspace::WorkspaceConversion;
use crate::stand_in::Fixture;
use crate::{config::modes::ModeName, model::Repository, scope::Caller};
use shoal_core::test_support::repository;
use shoal_protocol::space_names::SpaceSelector;

async fn registered(root: &std::path::Path, manager: &Fixture) -> Repository {
    let path = repository(root, "repo");
    manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap()
}

fn conversion() -> WorkspaceConversion {
    WorkspaceConversion {
        branch: "fix-login".into(),
        issue: None,
        claim: Default::default(),
        base: None,
        options: Default::default(),
        mode: ModeName::DEFAULT,
        agent: Default::default(),
    }
}

/// The refusal of converting the space `selector` names for `caller`.
async fn refusal(manager: &Fixture, selector: SpaceSelector, caller: &Caller) -> String {
    let refused = manager
        .spaces
        .convert_to_workspace(&manager.daemon(), &selector, conversion(), None, caller)
        .await
        .unwrap_err();
    format!("{refused:#}")
}

#[tokio::test]
async fn a_workspace_is_a_workspace_already() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();

    let refused = refusal(&manager, SpaceSelector::id(&workspace.id), Caller::root()).await;

    assert!(refused.contains("is a workspace already"), "{refused}");
}

#[tokio::test]
async fn a_mode_no_config_defines_is_refused_before_anything_changes() {
    let manager = Fixture::new().await;
    let repo = registered(manager.root.path(), &manager).await;
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    let conversion = WorkspaceConversion {
        mode: "missing".into(),
        agent: Default::default(),
        ..conversion()
    };

    let refused = manager
        .spaces
        .convert_to_workspace(
            &manager.daemon(),
            &SpaceSelector::id(&talk.id),
            conversion,
            None,
            Caller::root(),
        )
        .await
        .unwrap_err();

    assert!(
        format!("{refused:#}").contains("no mode missing"),
        "{refused:#}"
    );
    assert!(
        manager
            .spaces
            .find_space(&talk.id)
            .await
            .unwrap()
            .is_some_and(|space| space.worktree().is_none())
    );
}
