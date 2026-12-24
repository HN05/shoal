use crate::conversions::to_workspace::WorkspaceConversion;
use crate::stand_in::Fixture;
use crate::{model::Repository, scope::Caller};
use shoal_core::test_support::repository;
use shoal_core::test_support::stalls::{HANG_LIMIT, guard_within};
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
        head: crate::workspace::added::AddedHead::Branch {
            branch: "fix-login".into(),
            base: None,
        },
        issue: None,
        claim: Default::default(),
        path: None,
        git_profile: None,
        options: Default::default(),
    }
}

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
    let talk = manager.chat("talk", "missing", Some(&repo), None).await;

    let refused = manager
        .spaces
        .convert_to_workspace(
            &manager.daemon(),
            &SpaceSelector::id(&talk.id),
            conversion(),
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

#[tokio::test]
async fn a_running_chat_converts_when_its_repository_makes_the_target_mode_light() {
    let manager = Fixture::with_config("[machine]\nmax_heavy_agents = 0\n").await;
    let repo = registered(manager.root.path(), &manager).await;
    let light = "[modes.worker]\nweight = 'light'\n";
    manager
        .write_local_config(&repo.id, Some(light.into()))
        .await
        .unwrap();
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let (daemon, selector) = (manager.daemon(), SpaceSelector::id(&talk.id));

    let converting =
        manager
            .spaces
            .convert_to_workspace(&daemon, &selector, conversion(), None, Caller::root());
    // A hang guard: a conversion that takes the hand-overs twice waits on
    // itself for good.
    let started = guard_within(
        2 * HANG_LIMIT,
        "the conversion, which would wait on itself for good if it took the hand-overs twice",
        converting,
    )
    .await
    .unwrap();

    assert_eq!(started.workspace.id, talk.id);
    assert_eq!(
        started.workspace.branch().map(|branch| branch.as_str()),
        Some("fix-login")
    );
}
