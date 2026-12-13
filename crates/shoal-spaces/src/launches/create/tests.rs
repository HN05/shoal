use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::{global_config, repository};
use shoal_protocol::launches::{Launch, StartTarget};
use shoal_protocol::space_names::SpaceSelector;

/// A registered repository and an agent that starts without limits, which
/// `agents.default` names, with a chat mode without a repository that
/// reaches every space.
async fn machine(manager: &Fixture, temp: &tempfile::TempDir) -> crate::model::Repository {
    manager.config.publish(global_config(
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [agents]\ndefault = 'claude'\n[agents.profiles.claude]\ncommand = ['sh']\n\
         [modes.solo]\nworktree = false\nrepository = false\n\
         [modes.solo.permissions]\ncontrol_any_space = 'direct'\n",
    ));
    let path = repository(temp.path(), "repo");
    let path = path.to_str().unwrap().into();
    manager.register_repository(path, None, None).await.unwrap()
}

/// A creation in `repo` on `branch`.
fn on_branch(repo: &crate::model::Repository, branch: &str) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        branch: Some(branch.into()),
        ..Launch::default()
    }
}

/// A creation that names what only an agent takes, or nothing a branch
/// comes from, is refused before anything is recorded.
#[tokio::test]
async fn a_creation_refuses_an_agent_and_a_start_without_a_branch() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let repo = machine(&manager, temp).await;
    let with_agent = Launch {
        agent: Some("claude".into()),
        ..on_branch(&repo, "fix")
    };
    let without_branch = Launch {
        branch: None,
        ..on_branch(&repo, "fix")
    };

    for launch in [with_agent, without_branch] {
        assert!(
            manager
                .spaces
                .create_placed_workspace(&manager.daemon(), launch, (None, None), Caller::root())
                .await
                .is_err()
        );
    }
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
}

/// A creation that names no repository goes below the space it was made
/// in and in that space's repository, wherever the start was made.
#[tokio::test]
async fn a_creation_goes_below_where_it_was_made_in_that_repository() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let repo = machine(&manager, temp).await;
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let launch = Launch {
        branch: Some("child".into()),
        ..Launch::default()
    };
    let below = Some(SpaceSelector::id(&parent.id));

    let started = (manager.spaces.create_placed_workspace(
        &manager.daemon(),
        launch,
        (below, None),
        Caller::root(),
    ))
    .await
    .unwrap();

    let child = &started.workspace;
    assert_eq!(
        child.parent.as_ref().map(|parent| &parent.id),
        Some(&parent.id)
    );
    assert_eq!(child.repository_id(), &repo.id);
}

/// `--parent 0` names space 0, so the user's creation made in a workspace
/// goes top-level instead of below it.
#[tokio::test]
async fn a_creation_below_space_zero_is_top_level() {
    let manager = Fixture::new().await;
    let repo = machine(&manager, &manager.root).await;
    let made_in = manager
        .create_workspace(&repo.id, "made-in".into(), None, None, None)
        .await
        .unwrap();
    let launch = Launch {
        parent: Some(SpaceSelector::Number(0.into())),
        ..on_branch(&repo, "top")
    };
    let below = Some(SpaceSelector::id(&made_in.id));

    let started = (manager.spaces.create_placed_workspace(
        &manager.daemon(),
        launch,
        (below, None),
        Caller::root(),
    ))
    .await
    .unwrap();

    assert_eq!(
        started.workspace.parent.unwrap().id,
        shoal_ids::space_ids::SpaceId::root()
    );
}

/// An agent's scope stops at its own space, so it cannot name space 0.
#[tokio::test]
async fn an_agent_is_refused_space_zero_as_parent() {
    let manager = Fixture::new().await;
    let repo = machine(&manager, &manager.root).await;
    let own = manager
        .create_workspace(&repo.id, "own".into(), None, None, None)
        .await
        .unwrap();
    let launch = Launch {
        parent: Some(SpaceSelector::Number(0.into())),
        ..on_branch(&repo, "top")
    };

    let refused = (manager.spaces.create_placed_workspace(
        &manager.daemon(),
        launch,
        (None, None),
        &Caller::of_space(own.id.clone()),
    ))
    .await
    .unwrap_err();

    let refused = format!("{refused:#}");
    assert!(refused.contains("space 0 is outside"), "{refused}");
    let workspaces = manager.spaces.list_workspaces().await.unwrap();
    assert_eq!(workspaces.len(), 1, "{workspaces:?}");
}

/// A creation goes below its caller's space unless it names another: a
/// chat whose `control_any_space` permission reaches space 0 creates a
/// top-level workspace with `--parent 0`.
#[tokio::test]
async fn a_creation_goes_below_its_caller_unless_it_names_space_zero() {
    let manager = Fixture::new().await;
    let repo = machine(&manager, &manager.root).await;
    let master = manager.chat("master", "solo", None, None).await;
    let caller = Caller::of_space(master.id.clone());
    let create = async |branch: &str, parent: Option<SpaceSelector>| {
        let launch = Launch {
            parent,
            ..on_branch(&repo, branch)
        };
        let daemon = manager.daemon();
        let created =
            manager
                .spaces
                .create_placed_workspace(&daemon, launch, (None, None), &caller);
        created.await.unwrap().workspace
    };

    let below = create("below", None).await;
    let top = create("top", Some(SpaceSelector::Number(0.into()))).await;

    assert_eq!(below.parent.map(|parent| parent.id), Some(master.id));
    assert_eq!(
        top.parent.unwrap().id,
        shoal_ids::space_ids::SpaceId::root()
    );
}
