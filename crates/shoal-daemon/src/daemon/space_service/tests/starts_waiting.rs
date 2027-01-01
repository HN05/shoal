use crate::daemon::scope::Caller;
use shoal_agents::queue::state::{Measured, MeasuredKind, OneShotAdmission, Serving};
use shoal_core::test_support::stalls::guard;
use shoal_protocol::progress::Blocker;
use shoal_protocol::runs::CommandKey;
use shoal_selectors::Selector;
use shoal_store::watches::Changes;
use std::sync::Arc;
use tokio::sync::watch;

use crate::daemon::starts::{Opening, Preparing};
use crate::protocol::{QueuedLaunches, Work};
use crate::{
    daemon::{
        Manager,
        test_support::{commit, git, global_config, manager, repository, vouched_admin},
        workspace_files::Attacher,
    },
    model::{PreparationWait, Repository, Workspace},
    protocol::operations::{LaunchRequest, StartedWorkspace, WorkspaceStart},
    removal::{InspectionPolicy, UnsavedWork},
    state::{QueueState, WorkspaceState},
};
use shoal_protocol::config::permissions::Acting;
use shoal_protocol::{assignments::Done, space_names::SpaceSelector};

async fn register(manager: &Manager, temp: &tempfile::TempDir, name: &str) -> Repository {
    let checkout = repository(temp.path(), name);
    manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap()
}

/// A ready workspace on the new branch `name`.
async fn create(manager: &Manager, repository: &Repository, name: &str) -> Workspace {
    manager
        .create_workspace(&repository.id, name.into(), None, None, None)
        .await
        .unwrap()
}

/// Start a new workspace on branch `name` that nothing follows, its agent
/// waiting for `blockers`.
async fn start(
    manager: &Arc<Manager>,
    repository: &Repository,
    name: &str,
    blockers: Vec<Blocker>,
) -> StartedWorkspace {
    let start = WorkspaceStart::Name(name.into());
    start_on(manager, repository, (start, None), blockers).await
}

/// As [`start`] starts it, from `base` when given.
async fn start_on(
    manager: &Arc<Manager>,
    repository: &Repository,
    (start, base): (WorkspaceStart, Option<String>),
    blockers: Vec<Blocker>,
) -> StartedWorkspace {
    let (opening, preparing) = opening_and_preparing((start, base), blockers);
    manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repository.id).into(),
            opening,
            preparing,
            Caller::root(),
        )
        .await
        .unwrap()
}

/// The start of a new workspace that nothing follows, from `base` when
/// given, its agent waiting for `blockers`.
fn opening_and_preparing<'a>(
    (start, base): (WorkspaceStart, Option<String>),
    blockers: Vec<Blocker>,
) -> (Opening<'a>, Preparing<LaunchRequest>) {
    let opening = Opening {
        start,
        base,
        new: Default::default(),
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let preparing = Preparing {
        issue: None,
        claim: Default::default(),
        pr: None,
        agent: Some(Box::new(LaunchRequest::new(Some(
            "claude".parse().unwrap(),
        )))),
        waiting: None,
        queue_entry: None,
        blockers: blockers.into(),
        unfollowed: true,
        env: None,
    };
    (opening, preparing)
}

async fn read(manager: &Manager, workspace: &Workspace) -> Workspace {
    manager.spaces.workspace_by_id(&workspace.id).await.unwrap()
}

async fn done(manager: &Manager, workspace: &Workspace) {
    let selector = SpaceSelector::id(&workspace.id);
    manager
        .spaces
        .mark_space_done(manager, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_blocked_start_creates_its_worktree_from_the_default_branch_once_its_blocker_is_done() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    std::fs::write(api.path.join("api"), "api\n").unwrap();
    commit(&api.path, "api");
    let blocker = Blocker::Space(api.id.to_string());
    let started = start(&manager, &repo, "ui", vec![blocker]).await;
    // Recorded at once with its agent, while its preparation waits.
    assert!(started.operation.is_none());
    let entry = started.entry.as_ref().expect("its agent is queued");
    assert_eq!(entry.state, QueueState::Queued);
    let waits = Some(PreparationWait::Blockers {
        blocked_by: vec!["api".into()],
    });
    assert_eq!(started.workspace.preparation_waits, waits);
    let ui = *started.workspace;
    assert_eq!(ui.state, WorkspaceState::Preparing);

    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(!manager.operations.runs_in(&ui.id), "it started early");
    // A restart cuts nothing off there, since the next daemon starts it.
    let work = manager.work_an_exit_cuts_off().await.unwrap();
    assert_eq!(work, [Work::Other]);
    done(&manager, &api).await;
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(&ui.id));
    let ui = read(&manager, &ui).await;
    assert_eq!(ui.preparation_waits, None);
    // The blocker only held the start, which builds on none of its work.
    assert_eq!(ui.base_worktree, None);
    let selector = SpaceSelector::id(&ui.id);
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    assert!(!created.path.join("api").exists());
}

#[tokio::test]
async fn a_stopped_waiting_start_waits_for_its_agent_until_prepared_explicitly() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    let prepare = crate::protocol::operations::OperationSpec::Prepare {
        worktree: None,
        workspace: SpaceSelector::id(&ui.id),
        steps: Default::default(),
    };
    // While it waits for work, only that work starts it.
    let refused = manager.spaces.admit_explicit_preparation(&prepare).await;
    assert!(refused.is_err(), "{refused:?}");
    // A worktree it writes without working there has no such wait.
    let (space, held) = (ui.id.clone(), api.repository.worktree.id.clone());
    (manager.store)
        .write(move |tx| {
            let write = crate::model::Access::Write;
            shoal_spaces::accesses::records::grant(
                tx,
                &space,
                &held,
                write,
                Some(shoal_protocol::model::WorktreeHold::default()),
            );
            Ok(())
        })
        .await
        .unwrap();
    let held = crate::protocol::operations::OperationSpec::Prepare {
        worktree: Some(api.repository.worktree.id.clone()),
        workspace: SpaceSelector::id(&ui.id),
        steps: Default::default(),
    };
    (manager.spaces)
        .admit_explicit_preparation(&held)
        .await
        .unwrap();

    // Its stop cancels the agent waiting there and keeps the workspace.
    let selector = SpaceSelector::id(&ui.id);
    let stopped = manager
        .agents
        .stop_space_manually(&*manager, &selector, false, QueuedLaunches::Cancel)
        .await
        .unwrap();
    assert_eq!(stopped.cancelled.len(), 1);
    // The stop records that it waits for its agent, so a restore at once
    // prepares it, which no pass then starts again.
    let stopped = read(&manager, &ui).await;
    assert_eq!(stopped.preparation_waits, Some(PreparationWait::Stopped));
    manager
        .spaces
        .admit_explicit_preparation(&prepare)
        .await
        .unwrap();
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(!manager.operations.runs_in(&ui.id));
    assert_eq!(read(&manager, &ui).await.preparation_waits, None);
}

#[tokio::test]
async fn a_start_waits_for_disk_space_before_creating_its_worktree() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let low = "[machine.overload.warning]\ndisk_free_gib = 1000000000\n";
    manager.publish_config(global_config(low));
    let started = start(&manager, &repo, "ui", Vec::new()).await;
    assert!(started.operation.is_none());
    let ui = *started.workspace;
    assert_eq!(ui.preparation_waits, Some(PreparationWait::Disk));

    manager.publish_config(global_config(""));
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(&ui.id));
    // Its branch was never created, so the worktree comes from the default
    // branch as it is now.
    let branches = git(&repo.path, &["branch", "--list", "ui"]);
    assert_eq!(branches.trim(), "");
}

#[tokio::test]
async fn a_waiting_start_from_another_machine_prepares_as_the_caller_it_vouched_for() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let caller = vouched_admin(&manager, &api.id, Acting::Direct).await;
    let low = "[machine.overload.warning]\ndisk_free_gib = 1000000000\n";
    manager.publish_config(global_config(low));
    let ui = (WorkspaceStart::Name("ui".into()), None);
    let (opening, preparing) = opening_and_preparing(ui, Vec::new());
    let started = (manager.spaces)
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening,
            preparing,
            &caller,
        )
        .await
        .unwrap();
    let ui = *started.workspace;
    assert_eq!(ui.preparation_waits, Some(PreparationWait::Disk));

    manager.publish_config(global_config(""));
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    let worker = crate::daemon::operations::fake::take_in(&ui.id);
    let token = worker.token.as_ref().expect("the worker acts in a scope");
    let acting = manager.operations.caller(token).expect("its token is live");
    assert_eq!(acting.space_id, caller.space_id);
    assert_eq!(acting.vouched, caller.vouched);
}

#[tokio::test]
async fn a_waiting_start_goes_with_its_record() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&ui.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(
        manager
            .agents
            .queue_entries(&*manager,)
            .await
            .unwrap()
            .is_empty()
    );
    done(&manager, &api).await;
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(!manager.operations.runs_in(&ui.id));
}

#[tokio::test]
async fn a_release_after_its_agent_was_stopped_keeps_the_preparation_waiting() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    done(&manager, &api).await;
    // The stop lands after the pass found the blocker done.
    manager
        .agents
        .cancel_launches_in(&*manager, &ui.id)
        .await
        .unwrap();
    manager
        .spaces
        .release_preparation(&manager.daemon(), &ui.id)
        .await;
    assert!(!manager.operations.runs_in(&ui.id));
    assert!(read(&manager, &ui).await.preparation_waits.is_some());
}

#[tokio::test]
async fn a_stop_after_the_release_leaves_the_launch_to_the_started_preparation() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    done(&manager, &api).await;
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(&ui.id));
    // A stop that read the wait before the release cancels nothing.
    let cancelled = manager
        .agents
        .cancel_launches_while_preparation_waits(&*manager, &ui.id)
        .await
        .unwrap();
    assert!(cancelled.is_none());
    assert_eq!(
        manager
            .agents
            .queue_entries(&*manager,)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_restart_keeps_a_waiting_preparation_waiting() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    manager.spaces.interrupted_operations().await.unwrap();
    let after = read(&manager, &ui).await;
    assert_eq!(after.state, WorkspaceState::Preparing);
    assert_eq!(after.error, None);
    assert!(after.preparation_waits.is_some());
}

#[tokio::test]
async fn stopping_everything_stops_a_waiting_workspace() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    let targets = manager
        .agents
        .stop_targets(&*manager, QueuedLaunches::Cancel)
        .await
        .unwrap();
    assert!(targets.iter().any(|space| space.id == ui.id), "{targets:?}");
}

#[tokio::test]
async fn a_pass_that_read_the_wait_before_a_stop_keeps_the_stop() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    let read_before = read(&manager, &ui)
        .await
        .repository
        .worktree
        .preparation_waits
        .unwrap();
    manager
        .agents
        .cancel_launches_while_preparation_waits(&*manager, &ui.id)
        .await
        .unwrap();
    let pass = (&read_before, &PreparationWait::Disk);
    manager
        .spaces
        .note_preparation_wait(&ui.id, pass)
        .await
        .unwrap();
    let waits = read(&manager, &ui)
        .await
        .repository
        .worktree
        .preparation_waits;
    assert_eq!(waits, Some(PreparationWait::Stopped));
}

#[tokio::test]
async fn a_cancelled_queue_entry_leaves_its_preparation_to_a_restore() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let started = start(&manager, &repo, "ui", vec![blocker]).await;
    let entry = started.entry.as_ref().unwrap().id.clone();
    manager
        .agents
        .queue_remove(&*manager, entry.as_str(), Caller::root())
        .await
        .unwrap();
    let waits = read(&manager, &started.workspace)
        .await
        .repository
        .worktree
        .preparation_waits;
    assert_eq!(waits, Some(PreparationWait::Stopped));
}

#[tokio::test]
async fn a_stopped_start_without_an_agent_stays_stopped_once_disk_allows() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let low = "[machine.overload.warning]\ndisk_free_gib = 1000000000\n";
    manager.publish_config(global_config(low));
    let opening = Opening {
        start: WorkspaceStart::Name("ui".into()),
        base: None,
        new: Default::default(),
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let preparing = Preparing {
        issue: None,
        claim: Default::default(),
        pr: None,
        agent: None,
        waiting: None,
        queue_entry: None,
        blockers: Default::default(),
        unfollowed: true,
        env: None,
    };
    let started = manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening,
            preparing,
            Caller::root(),
        )
        .await
        .unwrap();
    let ui = *started.workspace;
    let targets = manager
        .agents
        .stop_targets(&*manager, QueuedLaunches::Cancel)
        .await
        .unwrap();
    assert!(targets.iter().any(|space| space.id == ui.id), "{targets:?}");
    let selector = SpaceSelector::id(&ui.id);
    (manager
        .agents
        .stop_space_manually(&*manager, &selector, false, QueuedLaunches::Cancel))
    .await
    .unwrap();
    manager.publish_config(global_config(""));
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(!manager.operations.runs_in(&ui.id));
    let waits = read(&manager, &ui)
        .await
        .repository
        .worktree
        .preparation_waits;
    assert_eq!(waits, Some(PreparationWait::Stopped));
}

/// Start a copy of `source`, which `selector` names, that waits for `api`,
/// with `git_profile`.
async fn start_copy(
    manager: &Arc<Manager>,
    repo: &Repository,
    (selector, api): (SpaceSelector, &Workspace),
    git_profile: Option<&str>,
) -> Workspace {
    let opening = Opening {
        start: WorkspaceStart::Copy {
            source: crate::protocol::CopySource {
                workspace: selector,
                checkpoint: None,
            },
            branch: Some("copy".into()),
            typed: false,
        },
        base: None,
        new: crate::daemon::workspace::NewWorkspace {
            git_profile,
            ..Default::default()
        },
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let preparing = Preparing {
        issue: None,
        claim: Default::default(),
        pr: None,
        agent: Some(Box::new(LaunchRequest::new(Some(
            "claude".parse().unwrap(),
        )))),
        waiting: None,
        queue_entry: None,
        blockers: vec![Blocker::Space(api.id.to_string())].into(),
        unfollowed: false,
        env: None,
    };
    let started = manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening,
            preparing,
            Caller::root(),
        )
        .await
        .unwrap();
    assert!(started.operation.is_none());
    *started.workspace
}

#[tokio::test]
async fn a_blocked_copy_takes_its_source_as_it_is_once_its_blockers_clear() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let source = create(&manager, &repo, "source").await;
    // Named by its number, which the wait may free and give another.
    let selector = SpaceSelector::parse(&Selector::from(source.number).to_string()).unwrap();
    let copy = start_copy(&manager, &repo, (selector, &api), None).await;
    assert!(copy.checkout.is_pending() && !copy.path.exists());
    let state = manager.store.state();
    let copied = shoal_spaces::workspace::pending_copy_source(&state, &copy.id).unwrap();
    assert_eq!(copied, Some(source.id.clone()));
    // The source's work goes on while the copy waits.
    std::fs::write(source.path.join("later"), "later\n").unwrap();
    done(&manager, &api).await;
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(&copy.id));
    let selector = SpaceSelector::id(&copy.id);
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    assert!(created.path.join("later").exists());
    assert!(!created.checkout.is_pending());
    assert!(created.copied_from.is_some());
}

#[tokio::test]
async fn a_start_waiting_for_no_such_space_records_nothing() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let blocker = Blocker::Space(shoal_ids::space_ids::SpaceId::generate().to_string());
    let opening = Opening {
        start: WorkspaceStart::Name("ui".into()),
        base: None,
        new: Default::default(),
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let preparing = Preparing {
        issue: None,
        claim: Default::default(),
        pr: None,
        agent: Some(Box::new(LaunchRequest::new(Some(
            "claude".parse().unwrap(),
        )))),
        waiting: None,
        queue_entry: None,
        blockers: vec![blocker].into(),
        unfollowed: true,
        env: None,
    };
    let refused = manager
        .spaces
        .start_workspace(
            &manager.daemon(),
            (&repo.id).into(),
            opening,
            preparing,
            Caller::root(),
        )
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    assert!(
        manager
            .agents
            .queue_entries(&*manager,)
            .await
            .unwrap()
            .is_empty()
    );
}

/// A workspace `api` whose worktree waits for the done of another, `gate`,
/// and a start `ui` whose `--base` names `api`: the two, then `gate`.
async fn waiting_on_a_pending_base(
    manager: &Arc<Manager>,
    repo: &Repository,
) -> (Workspace, Workspace, Workspace) {
    let gate = create(manager, repo, "gate").await;
    let blocker = Blocker::Space(gate.id.to_string());
    let api = *start(manager, repo, "api", vec![blocker]).await.workspace;
    let base = Some(Selector::from(api.number).to_string());
    let ui = WorkspaceStart::Name("ui".into());
    let started = start_on(manager, repo, (ui, base), Vec::new()).await;
    assert!(started.operation.is_none(), "ui waits for api's branch");
    let waits = Some(PreparationWait::Base {
        space: api.name.to_string(),
    });
    assert_eq!(started.workspace.preparation_waits, waits);
    (api, *started.workspace, gate)
}

#[tokio::test]
async fn a_start_on_a_base_space_waits_for_its_branch_then_stacks_on_it() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let (api, ui, gate) = waiting_on_a_pending_base(&manager, &repo).await;

    done(&manager, &gate).await;
    let daemon = manager.daemon();
    manager
        .spaces
        .start_waiting_preparations(&daemon, &Changes::Rebuild)
        .await
        .unwrap();
    // api's preparation goes, while ui still waits for api's worktree.
    assert!(manager.operations.runs_in(&api.id));
    assert!(!manager.operations.runs_in(&ui.id));
    let api = (manager.spaces)
        .create_pending_worktree(&*manager, &SpaceSelector::id(&api.id), None)
        .await
        .unwrap();
    std::fs::write(api.path.join("api"), "api\n").unwrap();
    commit(&api.path, "api");

    manager
        .spaces
        .start_waiting_preparations(&daemon, &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(&ui.id));
    let created = (manager.spaces)
        .create_pending_worktree(&*manager, &SpaceSelector::id(&ui.id), None)
        .await
        .unwrap();
    assert!(created.path.join("api").exists());
    let base = created.base_writer().map(|base| &base.id);
    assert_eq!(base, Some(&api.id));
}

#[tokio::test]
async fn a_start_whose_base_space_is_removed_first_fails_its_creation() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let (api, ui, _) = waiting_on_a_pending_base(&manager, &repo).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&api.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    // Nothing is left to wait for, so the preparation goes and fails.
    let daemon = manager.daemon();
    manager
        .spaces
        .start_waiting_preparations(&daemon, &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(&ui.id));
    let failed = (manager.spaces)
        .create_pending_worktree(&*manager, &SpaceSelector::id(&ui.id), None)
        .await
        .unwrap_err();
    assert!(format!("{failed:#}").contains("was removed"), "{failed:#}");
    assert_eq!(read(&manager, &ui).await.state, WorkspaceState::Failed);
}

#[tokio::test]
async fn a_stopped_start_on_a_base_space_without_a_branch_keeps_waiting_through_setup() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let (_, ui, _) = waiting_on_a_pending_base(&manager, &repo).await;
    let selector = SpaceSelector::id(&ui.id);
    manager
        .agents
        .stop_space_manually(&*manager, &selector, false, QueuedLaunches::Cancel)
        .await
        .unwrap();
    assert_eq!(
        read(&manager, &ui).await.preparation_waits,
        Some(PreparationWait::Stopped)
    );
    let prepare = crate::protocol::operations::OperationSpec::Prepare {
        worktree: None,
        workspace: selector,
        steps: Default::default(),
    };
    let refused = manager.spaces.admit_explicit_preparation(&prepare).await;
    assert!(refused.is_err(), "{refused:?}");
    let ui = read(&manager, &ui).await;
    assert_eq!(ui.preparation_waits, Some(PreparationWait::Stopped));
    assert_ne!(ui.state, WorkspaceState::Failed);
}

#[tokio::test]
async fn a_start_on_an_existing_branch_waits_for_its_base_space_s_branch() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    git(&repo.path, &["branch", "topic"]);
    let gate = create(&manager, &repo, "gate").await;
    let blocker = Blocker::Space(gate.id.to_string());
    let api = *start(&manager, &repo, "api", vec![blocker]).await.workspace;
    let topic = WorkspaceStart::Branch("topic".into());
    let base = Some(Selector::from(api.number).to_string());
    let started = start_on(&manager, &repo, (topic, base), Vec::new()).await;
    assert!(started.operation.is_none(), "topic waits for api's branch");
    let waits = Some(PreparationWait::Base {
        space: api.name.to_string(),
    });
    assert_eq!(started.workspace.preparation_waits, waits);
}

#[tokio::test]
async fn swapping_a_pending_prerequisite_keeps_the_queue_and_downstream_wait() {
    use shoal_protocol::protocol::SpaceChange;
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let first = start(
        &manager,
        &repo,
        "first",
        vec![Blocker::Space(api.id.to_string())],
    )
    .await;
    let ui = start(
        &manager,
        &repo,
        "ui",
        vec![Blocker::Space(api.id.to_string())],
    )
    .await;
    let id = &ui.workspace.id;
    let entry = ui.entry.unwrap().id;
    let later = start(
        &manager,
        &repo,
        "later",
        vec![Blocker::Space(id.to_string())],
    )
    .await;
    let selector = SpaceSelector::id(id);
    let swap = |target: String| SpaceChange {
        name: Some("new name".into()),
        remove_blocker: vec![api.id.to_string()],
        add_blocker: vec![target],
        reason: Some("Wait for the new prerequisite".into()),
        ..Default::default()
    };
    let caller = vouched_admin(&manager, &api.id, Acting::Direct).await;
    let set = async |change| {
        manager
            .spaces
            .set_space(&*manager, &caller, &selector, change)
            .await
    };
    for invalid in [id.to_string(), entry.to_string(), "absent".into()] {
        assert!(set(swap(invalid)).await.is_err());
        let unchanged = read(&manager, &ui.workspace).await;
        assert_eq!(unchanged.name, ui.workspace.name);
        assert_eq!(
            unchanged.progress.unwrap().blockers[0].target,
            api.id.as_str()
        );
    }
    let gate = manager.agents.claim_admission().await.unwrap();
    let edit = set(swap(first.entry.unwrap().id.to_string()));
    tokio::pin!(edit);
    tokio::select! {
        result = &mut edit => panic!("edited during admission: {result:?}"),
        _ = guard("a refused claim", manager.claims.refused.notified()) => {}
    }
    let unchanged = read(&manager, &ui.workspace).await;
    assert_eq!(
        unchanged.progress.unwrap().blockers[0].target,
        api.id.as_str()
    );
    gate.release().await.unwrap();
    let updated = edit.await.unwrap();
    let blockers = updated.space.progress.unwrap().blockers;
    assert_eq!(blockers.len(), 1);
    assert_eq!(blockers[0].target, first.workspace.id.as_str());
    assert_eq!(blockers[0].reason, "Wait for the new prerequisite");
    manager.spaces.interrupted_operations().await.unwrap();
    manager
        .spaces
        .release_preparation(&manager.daemon(), id)
        .await;
    assert!(!manager.operations.runs_in(id));
    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    let held = entries.iter().find(|item| item.id == entry).unwrap();
    assert!(
        held.blockers.contains(&first.workspace.id.to_string()),
        "{held:?}"
    );
    let downstream = read(&manager, &later.workspace).await;
    assert_eq!(downstream.progress.unwrap().blockers[0].target, id.as_str());
    set(SpaceChange {
        remove_blocker: vec![Selector::from(first.workspace.number).to_string()],
        ..Default::default()
    })
    .await
    .unwrap();
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(id));
    assert!(!manager.operations.runs_in(&later.workspace.id));
    set(SpaceChange {
        add_blocker: vec![api.id.to_string()],
        ..Default::default()
    })
    .await
    .unwrap();
    assert!(manager.operations.runs_in(id));
    assert!(manager.spaces.space_blocked(id).await.unwrap());
}

#[tokio::test]
async fn removing_reopened_work_holds_the_chain_until_its_replacement_finishes() {
    use shoal_protocol::protocol::SpaceChange;
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let ui = start(
        &manager,
        &repo,
        "ui",
        vec![Blocker::Space(api.id.to_string())],
    )
    .await;
    let id = &ui.workspace.id;
    let later = start(
        &manager,
        &repo,
        "later",
        vec![Blocker::Space(id.to_string())],
    )
    .await;
    done(&manager, &api).await;
    std::fs::write(api.path.join("more"), "more").unwrap();
    commit(&api.path, "more");
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&api.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    manager.agents.dispatch_queue(&*manager).await.unwrap();
    assert!(!manager.operations.runs_in(id));
    let entries = manager.agents.queue_entries(&*manager).await.unwrap();
    let pending = entries
        .iter()
        .find(|e| e.id == ui.entry.as_ref().unwrap().id)
        .unwrap();
    assert_eq!(pending.state, QueueState::Queued);
    let command = format!(
        "shoal set {} --remove-blocker {}",
        SpaceSelector::Number(ui.workspace.number),
        api.id
    );
    let progress = manager
        .visible_progress(&SpaceSelector::id(id))
        .await
        .unwrap()
        .unwrap();
    assert!(progress.blockers[0].name.contains(&command), "{progress:?}");
    assert!(
        pending
            .blockers
            .iter()
            .any(|label| label.contains(&command)),
        "{pending:?}"
    );
    let replacement = create(&manager, &repo, "replacement").await;
    let change = SpaceChange {
        remove_blocker: vec![api.id.to_string()],
        add_blocker: vec![replacement.id.to_string()],
        ..Default::default()
    };
    manager
        .spaces
        .set_space(&*manager, Caller::root(), &SpaceSelector::id(id), change)
        .await
        .unwrap();
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(!manager.operations.runs_in(id));
    done(&manager, &replacement).await;
    manager.poll_blockers().await.unwrap();
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &Changes::Rebuild)
        .await
        .unwrap();
    assert!(manager.operations.runs_in(id));
    assert!(!manager.operations.runs_in(&later.workspace.id));
    assert_eq!(
        read(&manager, &later.workspace)
            .await
            .progress
            .unwrap()
            .blockers[0]
            .target,
        id.as_str()
    );
}

mod wakes;

/// A `shoal run test` waiting to run in `workspace` of `repository`, with
/// the reason its stop gives once something stops it.
fn waiting_command<'a>(
    manager: &'a Manager,
    repository: &Repository,
    workspace: &Workspace,
) -> (OneShotAdmission<'a>, watch::Receiver<Option<String>>) {
    let (stop, stopped) = watch::channel(None);
    let serving = Serving {
        space: workspace.id.clone(),
        queued_after: 0,
    };
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("test".into())),
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let admission = manager.agents.agent_queue().request_measured(
        &repository.id,
        Some(serving),
        measured,
        false,
        move |reason: &str| drop(stop.send_replace(Some(reason.to_owned()))),
    );
    (admission, stopped)
}

#[tokio::test]
async fn removing_a_waiting_workspace_cancels_a_command_waiting_there() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    // A suspended queue admits nothing, so the command waits.
    manager.agents.suspend_queue(true).await;
    let (admission, stopped) = waiting_command(&manager, &repo, &ui);
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&ui.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(stopped.borrow().as_deref(), Some("its space was removed"));
    // Neither the capacity freed later nor a space taking its number starts
    // it.
    let web = create(&manager, &repo, "web").await;
    assert_eq!(web.number, ui.number);
    manager.agents.suspend_queue(false).await;
    let queue = manager.agents.agent_queue();
    assert_eq!(queue.admit_oneshot(&admission.id()), Some(false));
}

#[tokio::test]
async fn stopping_a_waiting_workspace_cancels_a_command_waiting_there() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let blocker = Blocker::Space(api.id.to_string());
    let ui = *start(&manager, &repo, "ui", vec![blocker]).await.workspace;
    manager.agents.suspend_queue(true).await;
    let (_admission, stopped) = waiting_command(&manager, &repo, &ui);
    manager
        .agents
        .stop_space_manually(
            &*manager,
            &SpaceSelector::id(&ui.id),
            false,
            QueuedLaunches::Cancel,
        )
        .await
        .unwrap();
    assert_eq!(stopped.borrow().as_deref(), Some("its space was stopped"));
}
