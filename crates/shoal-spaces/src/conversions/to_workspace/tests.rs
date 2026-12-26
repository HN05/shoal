use crate::conversions::to_workspace::WorkspaceConversion;
use crate::stand_in::Fixture;
use crate::{model::Repository, scope::Caller};
use shoal_core::test_support::repository;
use shoal_core::test_support::stalls::{HANG_LIMIT, guard, guard_within};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::state::WorkspaceState;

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

#[tokio::test]
async fn a_chat_converts_to_a_worktree_with_the_build_outputs_its_mode_takes() {
    use crate::stand_in::{Supplied, seeds::Recorded};
    let recorded = Recorded::default();
    let seeds = recorded.clone();
    let config = format!(
        "{}[machine]\nmax_heavy_agents = 1000\n",
        crate::stand_in::CONFIG
    );
    let manager = Fixture::supplying(&config, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let repo = registered(manager.root.path(), &manager).await;
    let mut converted = Vec::new();
    for (mode, branch) in [("plan", "read"), ("worker", "built")] {
        let talk = manager.chat(mode, mode, Some(&repo), None).await;
        manager.run_agent(&talk.id).await;
        let conversion = WorkspaceConversion {
            head: crate::workspace::added::AddedHead::Branch {
                branch: branch.into(),
                base: None,
            },
            ..conversion()
        };
        let selector = SpaceSelector::id(&talk.id);
        let started = (manager.spaces)
            .convert_to_workspace(
                &manager.daemon(),
                &selector,
                conversion,
                None,
                Caller::root(),
            )
            .await
            .unwrap();
        converted.push(started.workspace.repository.worktree.id);
    }

    let seeded: Vec<_> = (recorded.starts.lock().unwrap().iter())
        .map(|(worktree, _)| worktree.clone())
        .collect();
    assert_eq!(seeded, converted[1..]);
}

/// Its post-setup hook may still run in a worktree that needs no setup.
#[tokio::test]
async fn a_ready_worktree_takes_no_agent_before_its_preparation_is_recorded() {
    use crate::conversions::steps::{Step, ToWorkspaceState};
    use crate::stand_in::{Supplied, queue};
    use shoal_protocol::conversion_status::ConversionWait;
    let paused = std::sync::Arc::new(queue::Paused::default());
    let before_preparation = Some(paused.clone());
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.queue = Box::new(queue::Empty {
            before_preparation: before_preparation.clone(),
            ..Default::default()
        });
    })
    .await;
    let repo = registered(manager.root.path(), &manager).await;
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let (daemon, selector) = (manager.daemon(), SpaceSelector::id(&talk.id));
    let step = || {
        let conversion = crate::conversions::pending::conversion(&manager.store.state(), &talk.id);
        conversion.unwrap().map(|conversion| conversion.step)
    };

    let converting =
        manager
            .spaces
            .convert_to_workspace(&daemon, &selector, conversion(), None, Caller::root());
    let relocating = async {
        guard("the preparation", paused.reached.notified()).await;
        let made = manager.spaces.workspace_by_id(&talk.id).await.unwrap();
        manager
            .spaces
            .relocate_finished_turn(&*manager, &talk.id)
            .await;
        let status = manager.spaces.conversion_status(&*manager, &talk.id).await;
        let shown = (made.state, step(), status.unwrap().unwrap().waits);
        paused.goes_on.add_permits(1);
        shown
    };
    let (started, shown) = tokio::join!(converting, relocating);

    started.unwrap();
    let creating = Step::ToWorkspace(ToWorkspaceState::Creating);
    assert_eq!(
        shown,
        (
            WorkspaceState::Ready,
            Some(creating),
            Some(ConversionWait::Worktree)
        )
    );
    let preparing = Step::ToWorkspace(ToWorkspaceState::Preparing);
    assert_eq!(step(), Some(preparing));
}
