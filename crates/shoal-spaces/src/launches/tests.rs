use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_protocol::launches::{ItemChoice, Launch, LaunchSource, SpaceChoice, StartTarget};
use shoal_protocol::space_names::SpaceSelector;

#[test]
fn a_launch_holds_each_commit_it_carried_once() {
    let commit = shoal_refs::CommitId::from("0123456789abcdef0123456789abcdef01234567");
    let files = shoal_refs::CommitId::from("89abcdef0123456789abcdef0123456789abcdef");
    let launch = |files: &shoal_refs::CommitId| shoal_protocol::launches::Launch {
        forwarded: Some(shoal_protocol::launches::Carried {
            origin: Some("https://forge.example/team/app".into()),
            commit: Some(commit.clone()),
            ..Default::default()
        }),
        carried_copy: Some(shoal_protocol::launches::CarriedCopy {
            files: files.clone(),
            name: "fix-copy".into(),
        }),
        ..Default::default()
    };
    let held = |files| crate::launches::carried_commits(&launch(files)).unwrap().1;
    assert_eq!(held(&files), [commit.clone(), files.clone()]);
    // A copy without unsaved files carried them as its base.
    assert_eq!(held(&commit), std::slice::from_ref(&commit));
}

async fn offline_machine(manager: &Fixture) -> crate::model::Repository {
    crate::stand_in::configure(
        manager,
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [modes.solo]\nworktree = false\nrepository = false\n\
         [modes.solo.permissions]\ncontrol_any_space = 'direct'\n\
         [agents.profiles.claude]\ncommand = ['sh']\n",
    )
    .await;
    let repo = manager.repository("repo").await;
    crate::stand_in::git(&repo.path, &["config", "protocol.allow", "never"]);
    let remote = ["remote", "add", "origin", "https://github.com/team/repo"];
    crate::stand_in::git(&repo.path, &remote);
    repo
}

fn launch_on_branch(repo: &crate::model::Repository, branch: Option<&str>) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        branch: branch.map(Into::into),
        ..Launch::default()
    }
}

#[tokio::test]
async fn a_chat_check_with_in_is_refused_naming_read() {
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    let base = Some("main".into());
    let fix = (manager.create_workspace(&repo.id, "fix".into(), base, None, None))
        .await
        .unwrap();
    let hosted = Launch {
        in_workspace: Some(SpaceChoice::Space(SpaceSelector::id(&fix.id))),
        mode: Some("chat".into()),
        ..Launch::default()
    };

    let refused = manager
        .spaces
        .check_launch(&*manager, hosted, Caller::root())
        .await
        .unwrap_err();

    assert!(format!("{refused:#}").contains("--read"), "{refused:#}");
}

#[tokio::test]
async fn a_chat_check_leaves_a_plan_issue_to_a_picker() {
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    let launch = Launch {
        target: Some(StartTarget::Repository(repo.id.to_string())),
        mode: Some("plan".into()),
        issue: Some(ItemChoice::Pick),
        agent: Some("claude".into()),
        ..Launch::default()
    };

    let checked = manager
        .spaces
        .check_launch(&*manager, launch.clone(), Caller::root())
        .await;

    assert!(checked.unwrap().is_none());
    let started = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await;
    let error = format!("{:#}", started.unwrap_err());
    assert!(error.contains("missing issue"), "{error}");
}

#[tokio::test]
async fn a_check_answers_the_workspace_that_has_the_branch() {
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    let base = Some("main".into());
    let fix = (manager.create_workspace(&repo.id, "fix".into(), base, None, None))
        .await
        .unwrap();
    let named = Launch {
        name: Some("other".into()),
        ..launch_on_branch(&repo, Some("fix"))
    };

    let checked = manager.spaces.check_launch(
        &*manager,
        launch_on_branch(&repo, Some("fix")),
        Caller::root(),
    );

    assert_eq!(
        checked.await.unwrap().map(|workspace| workspace.id),
        Some(fix.id)
    );
    assert!(
        manager
            .spaces
            .check_launch(&*manager, named, Caller::root())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_check_takes_the_callers_own_space_as_no_named_parent() {
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    let base = Some("main".into());
    let fix = (manager.create_workspace(&repo.id, "fix".into(), base, None, None))
        .await
        .unwrap();
    let other =
        (manager.create_workspace(&repo.id, "other".into(), Some("main".into()), None, None))
            .await
            .unwrap();
    let below = |parent: &shoal_ids::space_ids::SpaceId| Launch {
        parent: Some(SpaceSelector::id(parent)),
        ..launch_on_branch(&repo, Some("fix"))
    };

    let checked = manager
        .spaces
        .check_launch(
            &*manager,
            below(&shoal_ids::space_ids::SpaceId::root()),
            Caller::root(),
        )
        .await
        .unwrap();

    assert_eq!(checked.map(|workspace| workspace.id), Some(fix.id));
    let refused = manager
        .spaces
        .check_launch(&*manager, below(&other.id), Caller::root())
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("--parent"), "{refused:#}");
}

#[tokio::test]
async fn a_check_refuses_what_creation_would_and_creates_nothing() {
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    let launch = Launch {
        git_profile: Some("missing".into()),
        ..launch_on_branch(&repo, Some("fix"))
    };

    assert!(
        manager
            .spaces
            .check_launch(&*manager, launch, Caller::root())
            .await
            .is_err()
    );
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_check_leaves_the_branch_to_a_picker() {
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    let launch = Launch {
        path: Some("/picked".into()),
        agent: Some("claude".into()),
        ..launch_on_branch(&repo, None)
    };

    let checked = manager
        .spaces
        .check_launch(&*manager, launch.clone(), Caller::root())
        .await;

    assert!(checked.unwrap().is_none());
    let started = manager
        .spaces
        .launch(
            &manager.daemon(),
            launch,
            LaunchSource::Manual,
            Caller::root(),
        )
        .await;
    let error = format!("{:#}", started.unwrap_err());
    assert!(error.contains("--path"), "{error}");
}

#[tokio::test]
async fn a_start_that_opens_no_worktree_records_the_base_it_names() {
    use crate::launches::space::Placed;
    use crate::start_plan::Planned;
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    let chat = manager.chat("talk", "chat", Some(&repo), None).await;
    let place = async |base: &str, blockers: Vec<String>| {
        let launch = Launch {
            base: Some(base.into()),
            blockers,
            ..launch_on_branch(&repo, None)
        };
        let caller = Caller::root();
        let shape = (manager.spaces.launch_shape(&*manager, &launch, caller)).await?;
        let placed = (manager
            .spaces
            .place_space(&*manager, &launch, &shape, caller))
        .await?;
        let Placed::New(placement) = placed else {
            panic!("{base} starts a worker");
        };
        let Planned::Left { base } = placement.worktree else {
            panic!("the start opens a worktree");
        };
        anyhow::Ok(base)
    };

    assert_eq!(
        place("main", vec![]).await.unwrap().as_deref(),
        Some("main")
    );
    let named = shoal_selectors::Selector::from(chat.number).to_string();
    let recorded = place(&named, vec![]).await.unwrap();
    assert_eq!(recorded.as_deref(), Some(chat.id.as_str()));

    let refused = place("later", vec![]).await.unwrap_err();
    assert!(format!("{refused:#}").contains("later"), "{refused:#}");
    let awaited = place("later", vec!["i7".into()]).await.unwrap();
    assert_eq!(awaited.as_deref(), Some("later"), "a blocker may make it");
}

#[tokio::test]
async fn a_start_places_a_worktree_with_the_build_outputs_its_mode_takes() {
    use crate::config::modes::BuildOutputs;
    use crate::launches::space::Placed;
    let manager = Fixture::new().await;
    let repo = offline_machine(&manager).await;
    crate::stand_in::configure(
        &manager,
        "[machine]\nmax_heavy_agents = 1000\n[machine.overload.disk]\nenabled = false\n\
         [modes.notes]\nbuilds = false\n",
    )
    .await;
    let starts = [
        ("audit", None, BuildOutputs::Unused),
        ("notes", Some("notes"), BuildOutputs::Unused),
        ("worker", Some("work"), BuildOutputs::Seeded),
    ];
    for (mode, branch, expected) in starts {
        let launch = Launch {
            mode: Some(mode.into()),
            base: Some("main".into()),
            ..launch_on_branch(&repo, branch)
        };
        let caller = Caller::root();
        let shape = (manager.spaces.launch_shape(&*manager, &launch, caller))
            .await
            .unwrap();

        let placed = (manager
            .spaces
            .place_space(&*manager, &launch, &shape, caller))
        .await
        .unwrap();

        let Placed::New(placement) = placed else {
            panic!("{mode} starts a worker");
        };
        assert!(placement.worktree.opened().is_some(), "{mode}");
        assert_eq!(placement.outputs, expected, "{mode}");
    }
}
