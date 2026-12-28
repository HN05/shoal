use crate::stand_in::Fixture;
use crate::{
    config::modes::ModeName,
    conversions::{Converting, Pending},
    events::{EventItem, EventKind},
};
use shoal_core::test_support::{git, repository};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::EventWorktree;
use shoal_protocol::state::WorkspaceState;
use shoal_protocol::{progress::ProgressChange, space_names::SpaceSelector};
use shoal_refs::BranchName;
use std::path::Path;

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

async fn converted_worktree(manager: &Fixture, id: &SpaceId) -> Option<EventWorktree> {
    (manager.space_events(None, 100).await.unwrap().into_iter())
        .find_map(|item| match item {
            EventItem::Event(event)
                if event.details.space_id == *id
                    && event.details.kind() == EventKind::Converted =>
            {
                Some(event.details.worktree)
            }
            _ => None,
        })
        .flatten()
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

    let worktree = EventWorktree {
        path: workspace.path.clone(),
        branch: workspace.branch().cloned(),
    };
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
        .read(move |db| crate::conversions::pending(db.state(), &id))
        .await
        .unwrap();
    let Some(Pending::Workspace(converting)) = pending else {
        panic!("expected the chat's restart to wait: {pending:?}");
    };
    let executions = manager.spaces.workspace_executions(&talk.id).await.unwrap();
    let agent = (executions.iter()).find(|recorded| recorded.agent.is_some());
    assert_eq!(
        agent.map(|recorded| &recorded.id),
        Some(&converting.execution)
    );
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
    assert_eq!(converted_worktree(&manager, &talk.id).await, Some(worktree));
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
    refused_branch("extra", "no mode extra").await;
}

#[tokio::test]
async fn a_branch_that_makes_the_target_mode_heavy_gives_the_chat_back() {
    refused_branch("worker", "max_heavy_agents").await;
}

async fn refused_branch(mode: &str, reason: &str) {
    let manager = Fixture::supplying("[machine]\nmax_heavy_agents = 0\n", |daemon| {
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
        format!("[modes.{mode}]\nweight = 'light'\n"),
    )
    .unwrap();
    git(&checkout, &["add", ".shoal.toml"]);
    git(&checkout, &["commit", "-qm", "Set light mode"]);
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk.clone(),
        mode: mode.into(),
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

    assert!(format!("{refused:#}").contains(reason), "{refused:#}");
    assert!(
        manager
            .spaces
            .find_space(&talk.id)
            .await
            .unwrap()
            .is_some_and(|space| space.worktree().is_none())
    );
    let kinds = kinds(&manager, &talk.id).await;
    assert!(!kinds.contains(&EventKind::Ready.to_string()), "{kinds:?}");
}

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

async fn failed_conversion(manager: &Fixture) -> SpaceId {
    let repo = manager.repository("repo").await;
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = Converting {
        chat: talk.clone(),
        mode: ModeName::DEFAULT,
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
            use shoal_store::test_support::lifecycles::put_workspace;
            put_workspace(tx, &id, WorkspaceState::Failed)?;
            let failed = crate::conversions::decide::Event::WorktreeFailed;
            crate::conversions::pending::change(tx, &id, &failed).map(drop)
        })
        .await
        .unwrap();
    talk.id
}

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

async fn step(manager: &Fixture, id: &SpaceId) -> Option<crate::conversions::steps::Step> {
    let id = id.clone();
    let conversion = (manager.store)
        .read(move |db| crate::conversions::pending::conversion(db.state(), &id))
        .await
        .unwrap();
    conversion.map(|conversion| conversion.step)
}

#[tokio::test]
async fn a_failed_worktree_is_taken_down_and_the_chat_given_back() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = failed_conversion(&manager).await;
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
async fn a_workspace_whose_containers_stay_waits_for_its_repair() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::StuckContainers)).await;
    let id = failed_conversion(&manager).await;

    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    use crate::conversions::steps::{Step, ToWorkspaceState};
    let repairing = Some(Step::ToWorkspace(ToWorkspaceState::Repairing));
    assert_eq!(step(&manager, &id).await, repairing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
    assert_eq!(workspace.state, WorkspaceState::Failed);
}

#[tokio::test]
async fn a_failed_worktree_git_disowned_is_taken_down() {
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = failed_conversion(&manager).await;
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
async fn a_retried_setup_takes_over_from_an_undo_a_restart_left() {
    use crate::conversions::steps::{Step, ToWorkspaceState};
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = failed_conversion(&manager).await;
    let space = id.clone();

    let moves = (manager.store)
        .write(move |tx| {
            use crate::workspace::lifecycle::move_space_to as move_to;
            let (failed, preparing) = ([WorkspaceState::Failed], [WorkspaceState::Preparing]);
            let retried = move_to(tx, &space, &failed, WorkspaceState::Preparing, None)?;
            let ended = move_to(tx, &space, &preparing, WorkspaceState::Failed, None)?;
            Ok([retried, ended])
        })
        .await
        .unwrap();
    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    use shoal_store::transitions::Transition;
    assert_eq!(moves, [Transition::Moved, Transition::Moved]);
    let repairing = Some(Step::ToWorkspace(ToWorkspaceState::Repairing));
    assert_eq!(step(&manager, &id).await, repairing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
}

#[tokio::test]
async fn an_undo_a_retried_setup_took_over_from_meanwhile_removes_nothing() {
    use crate::conversions::steps::{Step, ToWorkspaceState};
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = failed_conversion(&manager).await;
    let space = id.clone();
    let stale = (manager.store)
        .read(move |db| crate::conversions::pending::conversion(db.state(), &space))
        .await
        .unwrap()
        .unwrap();
    let space = id.clone();
    let moves = (manager.store)
        .write(move |tx| {
            use crate::workspace::lifecycle::move_space_to as move_to;
            let (failed, preparing) = ([WorkspaceState::Failed], [WorkspaceState::Preparing]);
            let retried = move_to(tx, &space, &failed, WorkspaceState::Preparing, None)?;
            let ended = move_to(tx, &space, &preparing, WorkspaceState::Failed, None)?;
            Ok([retried, ended])
        })
        .await
        .unwrap();

    manager.spaces.give_chat_back(&*manager, &id, &stale).await;

    use shoal_store::transitions::Transition;
    assert_eq!(moves, [Transition::Moved, Transition::Moved]);
    let repairing = Some(Step::ToWorkspace(ToWorkspaceState::Repairing));
    assert_eq!(step(&manager, &id).await, repairing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
}

#[tokio::test]
async fn a_chat_not_given_back_leaves_its_workspace_out_of_removal() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.execution_records = Box::new(crate::stand_in::execution_records::Unforgettable(
            daemon.recorded.clone(),
        ));
        daemon.leases = Box::new(crate::stand_in::leases::Unheld);
    })
    .await;
    let id = failed_conversion(&manager).await;

    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    use crate::conversions::steps::{Step, ToWorkspaceState};
    let repairing = Some(Step::ToWorkspace(ToWorkspaceState::Repairing));
    assert_eq!(step(&manager, &id).await, repairing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert_eq!(workspace.state, WorkspaceState::Failed);
}

#[tokio::test]
async fn a_failed_creation_s_undo_a_retry_took_over_from_removes_nothing() {
    use crate::conversions::steps::{Step, ToWorkspaceState};
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = failed_conversion(&manager).await;
    let space = id.clone();
    let moves = (manager.store)
        .write(move |tx| {
            use crate::workspace::lifecycle::move_space_to as move_to;
            let (failed, preparing) = ([WorkspaceState::Failed], [WorkspaceState::Preparing]);
            let retried = move_to(tx, &space, &failed, WorkspaceState::Preparing, None)?;
            let ended = move_to(tx, &space, &preparing, WorkspaceState::Failed, None)?;
            Ok([retried, ended])
        })
        .await
        .unwrap();

    manager.spaces.undo_failed_worktree(&*manager, &id).await;

    use shoal_store::transitions::Transition;
    assert_eq!(moves, [Transition::Moved, Transition::Moved]);
    let repairing = Some(Step::ToWorkspace(ToWorkspaceState::Repairing));
    assert_eq!(step(&manager, &id).await, repairing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
}

#[tokio::test]
async fn a_retried_creation_that_fails_once_a_retry_took_over_removes_nothing() {
    use crate::conversions::steps::{Step, ToWorkspaceState};
    let manager = giving_back(|| Box::new(crate::stand_in::leases::Unheld)).await;
    let id = failed_conversion(&manager).await;
    let space = id.clone();
    (manager.store)
        .write(move |tx| {
            use crate::workspace::lifecycle::move_space_to as move_to;
            let (failed, preparing) = ([WorkspaceState::Failed], [WorkspaceState::Preparing]);
            let retried = move_to(tx, &space, &failed, WorkspaceState::Preparing, None)?;
            let ended = move_to(tx, &space, &preparing, WorkspaceState::Failed, None)?;
            anyhow::ensure!(retried == ended, "{retried:?} {ended:?}");
            let failed = crate::conversions::decide::Event::WorktreeFailed;
            crate::conversions::pending::change(tx, &space, &failed).map(drop)
        })
        .await
        .unwrap();

    manager
        .spaces
        .relocate_finished_turns(&*manager)
        .await
        .unwrap();

    let repairing = Some(Step::ToWorkspace(ToWorkspaceState::Repairing));
    assert_eq!(step(&manager, &id).await, repairing);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert!(
        workspace.path.exists(),
        "{} removed",
        workspace.path.display()
    );
}

/// A conversion whose worktree waits for a seed build keeps nothing another
/// hand-over needs, and the pass that carries conversions on leaves it.
#[tokio::test]
async fn a_conversion_that_waits_for_its_seed_claims_no_hand_over() {
    use crate::stand_in::{CONFIG, Supplied, seeds::Paused};
    use shoal_core::test_support::stalls::guard;
    let paused = Paused::default();
    let seeds = paused.clone();
    let manager = Fixture::supplying(CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let repo = manager.repository("repo").await;
    let talk = manager.chat("talk", "worker", Some(&repo), None).await;
    manager.run_agent(&talk.id).await;
    let converting = tokio::spawn({
        let (daemon, chat) = (manager.daemon.clone(), talk.clone());
        async move {
            let converting = Converting {
                chat,
                mode: ModeName::DEFAULT,
            };
            let branch = "fix-login".into();
            (daemon.spaces)
                .create_converted_workspace(&*daemon, converting, branch, None, Default::default())
                .await
        }
    });
    guard("the seed's wait", paused.entered.notified()).await;

    let spaces = &manager.spaces;
    assert!(spaces.converting(&talk.id).await.unwrap());
    assert!(spaces.makes_converted_worktree(&talk.id).await.unwrap());
    let status = spaces.conversion_status(&*manager, &talk.id).await.unwrap();
    assert_eq!(
        status.and_then(|status| status.waits),
        Some(shoal_protocol::conversion_status::ConversionWait::Worktree)
    );
    guard("the pass", spaces.relocate_finished_turns(&*manager.daemon))
        .await
        .unwrap();
    let handover = spaces.claims.try_handovers([&talk.id]).await.unwrap();
    let handover = handover.expect("the conversion holds no hand-over");
    handover.release().await.unwrap();

    paused.finish.notify_one();
    let workspace = guard("the conversion", converting).await.unwrap().unwrap();
    assert!(workspace.path.exists());
}
