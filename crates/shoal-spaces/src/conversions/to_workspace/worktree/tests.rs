use crate::stand_in::Fixture;
use crate::{
    config::modes::ModeName,
    conversions::{Converting, Pending},
    events::{EventItem, EventKind},
};
use shoal_core::test_support::{git, repository};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;
use shoal_protocol::{progress::ProgressChange, space_names::SpaceSelector};
use shoal_refs::BranchName;
use shoal_store::transitions::Transition;
use std::path::Path;

/// The kinds of the journal's events about the space `id`.
async fn kinds(manager: &Fixture, id: &shoal_ids::space_ids::SpaceId) -> Vec<String> {
    (manager.space_events(None, 100).await.unwrap().into_iter())
        .filter_map(|item| match item {
            EventItem::Event(event) if event.details.space_id == *id => {
                Some(event.details.kind().to_string())
            }
            _ => None,
        })
        .collect()
}
#[tokio::test]
async fn a_chat_becomes_a_workspace_under_its_id_number_name_and_parent() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let lead = manager.chat("lead", "chat", Some(&repo), None).await;
    let talk = manager
        .chat("talk", "worker", Some(&repo), Some(&lead.id))
        .await;
    manager.run_agent(&talk.id).await;
    let status = ProgressChange::Status(Some("Reproduced".into()));
    (manager
        .spaces
        .set_progress(&*manager, &SpaceSelector::id(&talk.id), status))
    .await
    .unwrap();
    let converting = Converting {
        chat: talk.clone(),
        mode: ModeName::DEFAULT,
        carrying: Default::default(),
    };

    let workspace = manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "fix-login".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();

    assert_eq!(
        (&workspace.id, workspace.number, &workspace.name),
        (&talk.id, talk.number, &talk.name)
    );
    assert_eq!(
        workspace.branch().map(BranchName::as_str),
        Some("fix-login")
    );
    assert!(
        workspace.path.ends_with("fix-login"),
        "{:?}",
        workspace.path
    );
    assert_eq!(workspace.mode, Some(ModeName::DEFAULT));
    assert_eq!(workspace.parent.map(|parent| parent.id), Some(lead.id));
    let progress = workspace.progress.and_then(|progress| progress.status);
    assert_eq!(progress.as_deref(), Some("Reproduced"));
    let converted = manager.spaces.find_space(&talk.id).await.unwrap().unwrap();
    assert!(converted.worktree().is_some());
    let id = talk.id.clone();
    let pending = (manager.store)
        .read(move |db| crate::conversions::pending(db, &id))
        .await
        .unwrap();
    let Some(Pending::Workspace(converting)) = pending else {
        panic!("expected the chat's restart to wait: {pending:?}");
    };
    // The chat's agent hands its session over under the execution it runs as.
    let executions = manager.spaces.workspace_executions(&talk.id).await.unwrap();
    let agent = (executions.iter()).find(|recorded| recorded.agent.is_some());
    assert_eq!(
        agent.map(|recorded| &recorded.id),
        Some(&converting.execution)
    );
    // The space stays: its conversion is neither a removal nor a creation.
    let kinds = kinds(&manager, &talk.id).await;
    let converted = (kinds.iter())
        .position(|kind| *kind == EventKind::Converted.to_string())
        .unwrap_or_else(|| panic!("no conversion: {kinds:?}"));
    for gone in [
        EventKind::Created.to_string(),
        EventKind::Removed.to_string(),
    ] {
        assert!(!kinds[converted..].contains(&gone), "{kinds:?}");
    }
}

#[tokio::test]
async fn a_branch_another_workspace_holds_is_refused_before_anything_changes() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let holder = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk.clone(),
        mode: ModeName::DEFAULT,
        carrying: Default::default(),
    };

    let error = manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "fix-login".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap_err();

    assert!(
        format!("{error:#}").contains(holder.name.as_str()),
        "{error:#}"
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
async fn a_remote_branch_named_with_its_remote_opens_as_that_branch() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let remote = repository(root.path(), "remote");
    git(&remote, &["branch", "topic"]);
    let repo = manager.repository("repo").await;
    let checkout = repo.path.to_str().unwrap();
    let remote_path = remote.to_str().unwrap();
    git(
        Path::new(checkout),
        &["remote", "add", "origin", remote_path],
    );
    git(Path::new(checkout), &["fetch", "-q", "origin"]);
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk,
        mode: ModeName::DEFAULT,
        carrying: Default::default(),
    };

    let workspace = manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "origin/topic".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();

    assert_eq!(workspace.branch().map(BranchName::as_str), Some("topic"));
}

#[tokio::test]
async fn a_branch_only_the_remote_has_opens_without_a_fetch() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let remote = repository(root.path(), "remote");
    git(&remote, &["branch", "topic"]);
    let repo = manager.repository("repo").await;
    let remote_path = remote.to_str().unwrap();
    git(&repo.path, &["remote", "add", "origin", remote_path]);
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk,
        mode: ModeName::DEFAULT,
        carrying: Default::default(),
    };

    let workspace = manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "topic".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();

    let remote_head = git(&remote, &["rev-parse", "topic"]);
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);
    assert_eq!(head, remote_head);
}

#[tokio::test]
async fn a_new_branch_whose_namespace_a_branch_blocks_is_allocated_as_any() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    git(&repo.path, &["branch", "feature"]);
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk,
        mode: ModeName::DEFAULT,
        carrying: Default::default(),
    };

    let workspace = manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "feature/login".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();

    assert_eq!(
        workspace.branch().map(BranchName::as_str),
        Some("feature-2/login")
    );
}

#[tokio::test]
async fn a_mode_the_branch_does_not_define_gives_the_chat_back() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.execution_records = Box::new(crate::stand_in::execution_records::Commandless(
            daemon.recorded.clone(),
        ));
    })
    .await;
    let repo = manager.repository("repo").await;
    let checkout = repo.path.clone();
    git(&checkout, &["branch", "bare"]);
    std::fs::write(
        checkout.join(".shoal.toml"),
        "[modes.extra]\nkind = \"workspace\"\n",
    )
    .unwrap();
    git(&checkout, &["add", ".shoal.toml"]);
    git(&checkout, &["commit", "-qm", "Add a mode"]);
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk.clone(),
        mode: "extra".into(),
        carrying: Default::default(),
    };

    let refused = manager
        .spaces
        .create_converted_workspace(
            &*manager,
            converting,
            "bare".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap_err();

    assert!(
        format!("{refused:#}").contains("no mode extra"),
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
    // It was never ready for commands or leases to use.
    let kinds = kinds(&manager, &talk.id).await;
    assert!(!kinds.contains(&EventKind::Ready.to_string()), "{kinds:?}");
}

/// Converts the running disposable chat `scratch` to a workspace on
/// `branch`, where a branch `existing` exists. Returns the chat's ID with
/// the outcome.
async fn convert_disposable(
    manager: &Fixture,
    branch: &str,
) -> (SpaceId, anyhow::Result<crate::model::Workspace>) {
    let repo = manager.repository("repo").await;
    git(&repo.path, &["branch", "existing"]);
    let scratch = manager.disposable_chat("scratch", Some(&repo), None).await;
    manager.run_agent(&scratch.id).await;
    let converting = Converting {
        chat: scratch.clone(),
        mode: ModeName::DEFAULT,
        carrying: Default::default(),
    };
    let created = (manager.spaces)
        .create_converted_workspace(
            &**manager,
            converting,
            branch.into(),
            None,
            Default::default(),
        )
        .await;
    (scratch.id, created)
}

#[tokio::test]
async fn a_disposable_chat_becomes_a_disposable_workspace() {
    let manager = Fixture::new().await;

    let (id, created) = convert_disposable(&manager, "scratch-work").await;

    created.unwrap();
    let space = manager.spaces.space_by_id(&id).await.unwrap();
    assert!(space.worktree().is_some() && space.disposable);
}

#[tokio::test]
async fn a_disposable_chat_takes_no_existing_branch() {
    let manager = Fixture::new().await;

    let (id, created) = convert_disposable(&manager, "existing").await;

    let refused = format!("{:#}", created.unwrap_err());
    assert!(refused.contains("only to a new branch"), "{refused}");
    let space = manager.spaces.space_by_id(&id).await.unwrap();
    assert!(space.worktree().is_none() && space.disposable);
}

/// A chat of `manager` that became a workspace on `fix-login`, whose setup
/// a cancel interrupted, leaving it `state`, and whose conversion the
/// cancel then reached.
async fn cancelled_in(manager: &Fixture, state: WorkspaceState) -> SpaceId {
    let repo = manager.repository("repo").await;
    cancelled_with(manager, repo, state, "").await
}

/// As [`cancelled_in`], in `repo`, whose local config adds `config`.
async fn cancelled_with(
    manager: &Fixture,
    repo: crate::model::Repository,
    state: WorkspaceState,
    config: &str,
) -> SpaceId {
    // A setup to run keeps the new workspace preparing.
    let setup = format!("[setup]\ncommand = \"setup.sh\"\n{config}");
    manager
        .write_local_config(&repo.id, Some(setup))
        .await
        .unwrap();
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk.clone(),
        mode: ModeName::DEFAULT,
        carrying: Default::default(),
    };
    (manager.spaces)
        .create_converted_workspace(
            &**manager,
            converting,
            "fix-login".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let id = talk.id.clone();
    (manager.store)
        .write(move |tx| {
            shoal_store::test_support::lifecycles::put_workspace(tx, &id, state)?;
            let cancel = crate::conversions::decide::Event::Cancel;
            crate::conversions::pending::change(tx, &id, &cancel).map(drop)
        })
        .await
        .unwrap();
    talk.id
}

/// A fixture whose chats can give back what a workspace recorded, leasing
/// what `leases` holds.
async fn giving_back(leases: fn() -> Box<dyn crate::daemon::Leases>) -> Fixture {
    Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        daemon.execution_records = Box::new(crate::stand_in::execution_records::Commandless(
            daemon.recorded.clone(),
        ));
        daemon.leases = leases();
    })
    .await
}

/// The step the conversion of `id` stands at, while it runs.
async fn step(manager: &Fixture, id: &SpaceId) -> Option<crate::conversions::steps::Step> {
    let id = id.clone();
    let conversion = (manager.store)
        .read(move |db| crate::conversions::pending::conversion(db, &id))
        .await
        .unwrap();
    conversion.map(|conversion| conversion.step)
}

#[tokio::test]
async fn a_cancelled_conversion_takes_the_workspace_down_and_gives_the_chat_back() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = cancelled_in(&manager, WorkspaceState::Failed).await;
    let path = manager
        .spaces
        .workspace_by_id(&id)
        .await
        .unwrap()
        .path
        .clone();

    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    assert_eq!(step(&manager, &id).await, None);
    assert!(!path.exists(), "{} kept", path.display());
    let space = manager.spaces.find_space(&id).await.unwrap().unwrap();
    assert!(space.worktree().is_none(), "{space:?}");
}

#[tokio::test]
async fn a_workspace_whose_containers_stay_keeps_its_conversion_undoing() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::StuckContainers)).await;
    let id = cancelled_in(&manager, WorkspaceState::Failed).await;

    // The failure stays with this conversion: the pass itself goes on.
    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    use crate::conversions::steps::{Step, ToWorkspaceState};
    let undoing = Some(Step::ToWorkspace(ToWorkspaceState::Undoing));
    assert_eq!(step(&manager, &id).await, undoing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
}

#[tokio::test]
async fn a_cancel_once_the_workspace_got_past_its_setup_lets_the_conversion_go_on() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = cancelled_in(&manager, WorkspaceState::Ready).await;

    use crate::conversions::steps::{Step, ToWorkspaceState};
    let creating = Some(Step::ToWorkspace(ToWorkspaceState::Creating));
    assert_eq!(step(&manager, &id).await, creating);
}

/// Whether the conversion of `id` keeps that its workspace got past its
/// setup.
async fn kept_past_setup(manager: &Fixture, id: &SpaceId) -> bool {
    let id = id.clone();
    let pending = (manager.store)
        .read(move |db| crate::conversions::pending(db, &id))
        .await
        .unwrap();
    matches!(pending, Some(Pending::Workspace(to)) if to.past_setup)
}

#[tokio::test]
async fn a_conversion_keeps_that_its_workspace_got_ready_in_the_move_itself() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = cancelled_in(&manager, WorkspaceState::Preparing).await;
    assert!(!kept_past_setup(&manager, &id).await);

    let space = id.clone();
    (manager.store)
        .write(move |tx| {
            let from = [WorkspaceState::Preparing];
            crate::workspace::lifecycle::move_to(tx, &space, &from, WorkspaceState::Ready, None)
                .map(drop)
        })
        .await
        .unwrap();

    assert!(kept_past_setup(&manager, &id).await);
}

#[tokio::test]
async fn a_chat_being_given_back_past_setup_waits_while_its_workspace_failed_again() {
    use crate::conversions::steps::{Step, ToWorkspaceState};
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = cancelled_in(&manager, WorkspaceState::Preparing).await;
    let space = id.clone();
    let moves = (manager.store)
        .write(move |tx| {
            use crate::workspace::lifecycle::move_to;
            let (preparing, ready) = ([WorkspaceState::Preparing], [WorkspaceState::Ready]);
            let readied = move_to(tx, &space, &preparing, WorkspaceState::Ready, None)?;
            let failed = move_to(tx, &space, &ready, WorkspaceState::Failed, None)?;
            Ok([readied, failed])
        })
        .await
        .unwrap();
    assert_eq!(moves, [Transition::Moved, Transition::Moved]);

    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    let undoing = Some(Step::ToWorkspace(ToWorkspaceState::Undoing));
    assert_eq!(step(&manager, &id).await, undoing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
}

#[tokio::test]
async fn a_cancelled_conversion_takes_down_a_worktree_git_disowned() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = cancelled_in(&manager, WorkspaceState::Failed).await;
    let path = manager
        .spaces
        .workspace_by_id(&id)
        .await
        .unwrap()
        .path
        .clone();
    let admin_dir = git(&path, &["rev-parse", "--absolute-git-dir"]);
    std::fs::remove_dir_all(admin_dir.trim_end()).unwrap();

    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    assert_eq!(step(&manager, &id).await, None);
    assert!(!path.exists(), "{} kept", path.display());
}

#[tokio::test]
async fn a_failing_pre_remove_hook_keeps_the_workspace_of_a_cancelled_conversion() {
    use std::os::unix::fs::PermissionsExt;
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let repo = manager.repository("repo").await;
    let checkout = repo.path.clone();
    let hook = checkout.join("fail.sh");
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(&checkout, &["add", "fail.sh"]);
    git(&checkout, &["commit", "-qm", "Add a failing hook"]);
    let hooks = "[hooks]\npre_remove = \"fail.sh\"\n";
    let id = cancelled_with(&manager, repo, WorkspaceState::Failed, hooks).await;

    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    use crate::conversions::steps::{Step, ToWorkspaceState};
    let undoing = Some(Step::ToWorkspace(ToWorkspaceState::Undoing));
    assert_eq!(step(&manager, &id).await, undoing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
    assert_eq!(workspace.state, WorkspaceState::Failed);
}
