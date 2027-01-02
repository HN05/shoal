use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::move_tickets::MoveTicket;
use std::fs;

use super::Import;
use super::transfer::{exporter, import, importer, packaged_workspace};
use crate::daemon::agent_service::tests::queue::{launch_in, limit_globally};
use crate::daemon::restore::SpaceImport;
use crate::daemon::spaces::MovePacking;
use crate::model::HeldBy;
use crate::protocol::operations::OperationKind;
use crate::refusal::Reason;
use crate::state::QueueState;
use crate::{
    daemon::{
        Manager,
        test_support::{self, commit, install_hook_script},
    },
    execution::recovery,
    model::Workspace,
    process::identity,
    removal::UnsavedWork,
    transfer::{Carrying, ExportedSpace, ManifestExt, MoveDestination, MovePhase, MoveRecord},
};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use std::collections::BTreeMap;
use std::path::Path;

/// Export `space` for a move into a new file in `directory`, which may
/// delete nothing, and read it back.
pub(super) async fn export_moving(
    manager: &Manager,
    space: &SpaceSelector,
    directory: &std::path::Path,
) -> (ExportedSpace, Vec<u8>) {
    export_deleting(manager, space, directory, UnsavedWork::default()).await
}

/// Export `space` for a move into a new file in `directory`, which may
/// delete the `unsaved` work, and read it back.
async fn export_deleting(
    manager: &Manager,
    space: &SpaceSelector,
    directory: &std::path::Path,
    unsaved: UnsavedWork,
) -> (ExportedSpace, Vec<u8>) {
    let file = directory.join("moving.shoal");
    let packing = MovePacking {
        unsaved,
        destination: MoveDestination::File { path: file.clone() },
        carrying: Carrying::Subtree,
        again: false,
        ticket: MoveTicket::from("ticket".to_owned()),
    };
    let exported = manager
        .spaces
        .export_moving_space(manager, space, packing)
        .await
        .unwrap();
    (exported, fs::read(file).unwrap())
}

/// A workspace of the exporter whose agent stopped earlier, as its export
/// finds it.
async fn stopped_workspace(manager: &Manager, repo: &crate::model::Repository) -> Workspace {
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("work"), "work\n").unwrap();
    commit(&workspace.path, "work");
    {
        use crate::execution::recovery::RecordExt as _;
        let agent = shoal_protocol::executions::TrackedAgent::named("claude");
        let stage = shoal_protocol::executions::Stage::Stopping;
        let cause = shoal_protocol::agent_ends::EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        };
        let record = recovery::Record::new(&agent, Some(&cause), stage, None);
        let execution = ExecutionId::from("stopped-agent");
        (manager
            .agents
            .seed_saved_record(manager, &workspace.id, &execution, record, None))
        .await
        .unwrap();
    }
    workspace
}

/// The checkpoint of each workspace the package of `exported` holds.
fn exported_checkpoints(exported: &ExportedSpace) -> BTreeMap<SpaceId, CheckpointNumber> {
    (exported.manifest.packaged())
        .map(|packaged| {
            let kept = packaged.record.kept_worktree().unwrap();
            (packaged.record.space_id.clone(), kept.checkpoint.number)
        })
        .collect()
}

/// Have the removal hook of `repo`'s workspaces write a file into each.
async fn write_on_removal(manager: &Manager, repo: &crate::model::Repository, root: &Path) {
    let hook = root.join("write-on-removal");
    install_hook_script(&hook, "printf 'hooked' > hooked\n");
    let config = format!("hooks.pre_remove = '{}'\n", hook.display());
    (manager.write_local_config(&repo.id, Some(config)))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_moving_workspace_stays_until_its_import_ends_it() {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);

    let (exported, file) = export_moving(&exporting, &selector, source.path()).await;
    assert!(workspace.path.join("work").exists());
    let packaged = packaged_workspace(&exported.manifest);
    assert_eq!(packaged.record.agents.len(), 1);
    let restored = import(&importing, &target_repo, &file).await;
    assert_eq!(
        fs::read_to_string(restored.space.worktree().unwrap().path.join("work")).unwrap(),
        "work\n"
    );

    let ended = exporting
        .spaces
        .end_moved_space(
            &*exporting,
            &selector,
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap();
    assert!(ended.removed);
    assert!(!workspace.path.exists());
    let removed = exporting.spaces.removed_workspaces().await.unwrap();
    assert_eq!(removed[0].space_id, workspace.id);
    assert_eq!(removed[0].agents.len(), 1);
}

#[tokio::test]
async fn a_move_is_recorded_with_its_package_until_it_ends() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);

    let (exported, _) = export_moving(&exporting, &selector, source.path()).await;
    let record = recorded(&exporting, &workspace.id).await.unwrap();
    // The file is the destination, which has the package once it is written.
    assert_eq!(record.phase, MovePhase::Delivered);
    assert_eq!(record.checkpoints, exported_checkpoints(&exported));
    // The agent stopped earlier is no agent the move stopped.
    let saved = &record.saved_before[&workspace.id];
    assert!(
        saved.contains(&ExecutionId::from("stopped-agent")),
        "{saved:?}"
    );
    // The space is the move's until it ends: another move is refused,
    // and so is packing again, which only waits for a move in its first
    // phase, before anything else can fail, such as a directory it cannot
    // write, and either leaves the move as it was.
    for again in [false, true] {
        let packing = MovePacking {
            unsaved: UnsavedWork::default(),
            destination: MoveDestination::File {
                path: source.path().join("missing").join("again.shoal"),
            },
            carrying: Carrying::Subtree,
            again,
            ticket: MoveTicket::from("ticket".to_owned()),
        };
        let refused = exporting
            .spaces
            .export_moving_space(&*exporting, &selector, packing)
            .await;
        assert_eq!(
            Reason::of(&refused.unwrap_err()),
            Some(Reason::MoveInProgress)
        );
        assert_eq!(
            recorded(&exporting, &workspace.id).await,
            Some(record.clone())
        );
    }

    exporting
        .spaces
        .end_moved_space(
            &*exporting,
            &selector,
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap();
    assert!(recorded(&exporting, &workspace.id).await.is_none());
}

#[tokio::test]
async fn a_move_recorded_before_its_package_was_written_packs_again_under_its_record() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let destination = MoveDestination::File {
        path: source.path().join("moving.shoal"),
    };
    // As a daemon that stopped while it packed the space left it.
    let saved_before = [(workspace.id.clone(), ["earlier".into()].into())].into();
    let left = MoveRecord {
        space: workspace.id.clone(),
        destination: destination.clone(),
        ticket: shoal_ids::move_tickets::MoveTicket::generate(),
        carrying: Carrying::Subtree,
        unsaved: UnsavedWork::All,
        phase: MovePhase::Packing,
        checkpoints: Default::default(),
        saved_before,
    };
    let inserted = left.clone();
    (exporting.store)
        .write(move |tx| crate::daemon::spaces::export::records::insert(tx, &inserted))
        .await
        .unwrap();

    let selector = SpaceSelector::id(&workspace.id);
    let packing = |again| MovePacking {
        unsaved: UnsavedWork::default(),
        destination: destination.clone(),
        carrying: Carrying::Subtree,
        again,
        ticket: left.ticket.clone(),
    };
    // Only the move's finisher packs again under its record.
    let refused = exporting
        .spaces
        .export_moving_space(&*exporting, &selector, packing(false))
        .await;
    assert_eq!(
        Reason::of(&refused.unwrap_err()),
        Some(Reason::MoveInProgress)
    );
    let exported = (exporting
        .spaces
        .export_moving_space(&*exporting, &selector, packing(true)))
    .await
    .unwrap();
    let record = recorded(&exporting, &workspace.id).await.unwrap();
    assert_eq!(record.phase, MovePhase::Delivered);
    assert_eq!(record.checkpoints, exported_checkpoints(&exported));
    // What the move's caller let it delete, and what it saved before, stay.
    assert_eq!(
        (record.unsaved, record.saved_before),
        (left.unsaved, left.saved_before)
    );
}

#[tokio::test]
async fn a_step_of_an_earlier_move_leaves_a_later_move_of_the_space() {
    let (root, manager, _pid) = super::chat("talk").await;
    let chat = manager.spaces.chats().await.unwrap().remove(0);
    let selector = SpaceSelector::id(&chat.id);
    let (_, _) = export_moving(&manager, &selector, root.path()).await;
    // As a worker that outlived a restart, whose move a finisher ended.
    let earlier = MoveTicket::from("earlier".to_owned());

    let ended = (manager.spaces)
        .end_moved_space(&*manager, &selector, &earlier)
        .await
        .unwrap_err();
    assert_eq!(Reason::of(&ended), Some(Reason::MoveInProgress));
    let stopped = (manager.spaces)
        .abandon_move(&*manager, &selector, "it stays here", &earlier)
        .await
        .unwrap();
    assert!(stopped.is_empty());

    let record = recorded(&manager, &chat.id).await.unwrap();
    assert_eq!(record.ticket, MoveTicket::from("ticket".to_owned()));
}

#[tokio::test]
async fn an_abandoned_move_returns_the_agents_it_stopped_and_ends() {
    let (root, manager, _pid) = super::chat("talk").await;
    let chat = manager.spaces.chats().await.unwrap().remove(0);
    crate::daemon::test_support::report_session(&manager, &chat.id, "s1").await;
    let selector = SpaceSelector::id(&chat.id);
    let (_, _) = export_moving(&manager, &selector, root.path()).await;

    let stopped = manager
        .spaces
        .abandon_move(
            &*manager,
            &selector,
            "it stays here",
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap();
    let saved = manager
        .agents
        .saved_work(&*manager, &selector)
        .await
        .unwrap()
        .execution_ids();
    assert_eq!(saved.len(), 1);
    assert_eq!(stopped[&chat.id].iter().collect::<Vec<_>>(), [&saved[0]]);
    assert!(recorded(&manager, &chat.id).await.is_none());
    assert_eq!(manager.spaces.chats().await.unwrap()[0].id, chat.id);
}

#[tokio::test]
async fn files_written_before_the_export_end_with_the_workspace_the_caller_saw_clean() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);
    // As an agent writes when it stops, after the caller's check.
    fs::write(workspace.path.join("notes"), "notes\n").unwrap();
    export_moving(&exporting, &selector, source.path()).await;

    let ended = exporting
        .spaces
        .end_moved_space(
            &*exporting,
            &selector,
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap();
    assert!(ended.removed);
    assert!(!workspace.path.exists());
}

/// Whether the workspace `exporting` moves with every unsaved file it may
/// delete stays here once `change` changed it after its export, while the
/// move ends.
async fn changed_after_export_stays(change: impl FnOnce(&Path)) {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);
    export_deleting(&exporting, &selector, source.path(), UnsavedWork::All).await;

    change(&workspace.path);
    assert!(
        exporting
            .spaces
            .end_moved_space(
                &*exporting,
                &selector,
                &MoveTicket::from("ticket".to_owned())
            )
            .await
            .is_err()
    );
    assert!(
        exporting
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .is_ok()
    );
    assert!(workspace.path.join("newer").exists());
    assert!(recorded(&exporting, &workspace.id).await.is_none());
}

#[tokio::test]
async fn a_workspace_with_a_new_unsaved_file_after_its_export_stays() {
    changed_after_export_stays(|path| fs::write(path.join("newer"), "newer\n").unwrap()).await;
}

#[tokio::test]
async fn a_workspace_with_a_new_commit_after_its_export_stays() {
    changed_after_export_stays(|path| {
        fs::write(path.join("newer"), "newer\n").unwrap();
        commit(path, "newer");
    })
    .await;
}

#[tokio::test]
async fn a_moved_workspace_whose_removal_hook_writes_a_file_stays() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);
    // Its package holds unsaved files, which the end may then delete.
    fs::write(workspace.path.join("notes"), "notes\n").unwrap();
    export_moving(&exporting, &selector, source.path()).await;
    write_on_removal(&exporting, &source_repo, source.path()).await;

    let error = exporting
        .spaces
        .end_moved_space(
            &*exporting,
            &selector,
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("changed here after its export"),
        "{error:#}"
    );
    assert!(
        exporting
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .is_ok()
    );
    assert!(workspace.path.join("hooked").exists());
}

#[tokio::test]
async fn a_carried_workspace_whose_removal_hook_writes_a_file_keeps_the_move_here() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);
    let child = (exporting.spaces.create_child(
        &*exporting,
        &selector,
        "child".into(),
        None,
        Default::default(),
    ))
    .await
    .unwrap();
    let taking = UnsavedWork::taking(vec![child.id.clone()]);
    export_deleting(&exporting, &selector, source.path(), taking).await;
    write_on_removal(&exporting, &source_repo, source.path()).await;

    let error = exporting
        .spaces
        .end_moved_space(
            &*exporting,
            &selector,
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("changed here after its export"),
        "{error:#}"
    );
    for kept in [&workspace, &child] {
        assert!(exporting.spaces.workspace_by_id(&kept.id).await.is_ok());
    }
    assert!(child.path.join("hooked").exists());
}

#[tokio::test]
async fn a_moving_chat_stops_its_agent_and_stays_until_its_end() {
    let (root, manager, pid) = super::chat("plan-cache").await;
    let chat = manager.spaces.chats().await.unwrap().remove(0);
    crate::daemon::test_support::report_session(&manager, &chat.id, "s1").await;
    let selector = SpaceSelector::id(&chat.id);

    let (_, file) = export_moving(&manager, &selector, root.path()).await;
    assert_eq!(identity::capture(pid).unwrap(), None);
    assert_eq!(manager.spaces.chats().await.unwrap()[0].id, chat.id);
    let import = Import::read(&mut &file[..]).unwrap();
    assert!(import.manifest.space.record.worktree.is_none());

    let ended = manager
        .spaces
        .end_moved_space(&*manager, &selector, &MoveTicket::from("ticket".to_owned()))
        .await
        .unwrap();
    assert!(ended.removed);
    assert!(manager.spaces.chats().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_chat_without_a_session_moves_with_a_warning() {
    let (root, manager, pid) = super::chat("talk").await;
    let chat = manager.spaces.chats().await.unwrap().remove(0);
    let selector = SpaceSelector::id(&chat.id);

    let (exported, _) = export_moving(&manager, &selector, root.path()).await;
    let warned = (exported.warnings.iter()).any(|warning| warning.contains("talk"));
    assert!(warned, "{:?}", exported.warnings);
    assert_eq!(identity::capture(pid).unwrap(), None);
    manager
        .spaces
        .end_moved_space(&*manager, &selector, &MoveTicket::from("ticket".to_owned()))
        .await
        .unwrap();
    assert!(manager.spaces.chats().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_moving_chat_stops_the_chats_below_it_and_takes_them_at_its_end() {
    let (root, manager, _pid) = super::chat("lead").await;
    let lead = manager.spaces.chats().await.unwrap().remove(0);
    crate::daemon::test_support::report_session(&manager, &lead.id, "s1").await;
    let repo = manager.repositories.list().remove(0);
    let child = test_support::chat(&manager, "child", "chat", Some(&repo), Some(&lead.id)).await;
    let mut process = test_support::agent_process(&manager, &child.id).await;
    let selector = SpaceSelector::id(&lead.id);

    let confirmed = UnsavedWork::taking(vec![child.id.clone()]);
    let (_, file) = export_deleting(&manager, &selector, root.path(), confirmed).await;
    process.wait().unwrap();
    assert_eq!(manager.spaces.chats().await.unwrap().len(), 2);
    let import = Import::read(&mut &file[..]).unwrap();
    let carried: Vec<_> = (import.manifest.carried.iter())
        .map(|carried| &carried.space.record.space_id)
        .collect();
    assert_eq!(carried, [&child.id]);

    manager
        .spaces
        .end_moved_space(&*manager, &selector, &MoveTicket::from("ticket".to_owned()))
        .await
        .unwrap();
    assert!(manager.spaces.chats().await.unwrap().is_empty());
}

/// A workspace of `exporting` with a child, whose agent wrote a file
/// while it stopped, after the caller's check, moving with it.
async fn moving_with_child(
    source: &Path,
    exporting: &Manager,
    repo: &crate::model::Repository,
) -> (Workspace, Workspace, ExportedSpace) {
    let workspace = stopped_workspace(exporting, repo).await;
    let selector = SpaceSelector::id(&workspace.id);
    let child = (exporting.spaces.create_child(
        exporting,
        &selector,
        "child".into(),
        None,
        Default::default(),
    ))
    .await
    .unwrap();
    fs::write(child.path.join("notes"), "notes\n").unwrap();
    let taking = UnsavedWork::taking(vec![child.id.clone()]);
    let (exported, _) = export_deleting(exporting, &selector, source, taking).await;
    (workspace, child, exported)
}

#[tokio::test]
async fn a_moving_workspace_takes_the_workspace_below_it_at_its_end() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let (workspace, child, exported) =
        moving_with_child(source.path(), &exporting, &source_repo).await;
    assert!(child.path.exists());
    assert_eq!(exported_checkpoints(&exported).len(), 2);

    let selector = SpaceSelector::id(&workspace.id);
    let ended = exporting
        .spaces
        .end_moved_space(
            &*exporting,
            &selector,
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap();
    assert!(ended.removed);
    assert!(!child.path.exists());
    let removed = exporting.spaces.removed_workspaces().await.unwrap();
    assert_eq!(removed.len(), 2);
}

#[tokio::test]
async fn a_child_that_changed_after_its_export_keeps_both_here() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let (workspace, child, _) = moving_with_child(source.path(), &exporting, &source_repo).await;
    fs::write(child.path.join("newer"), "newer\n").unwrap();

    let selector = SpaceSelector::id(&workspace.id);
    assert!(
        exporting
            .spaces
            .end_moved_space(
                &*exporting,
                &selector,
                &MoveTicket::from("ticket".to_owned())
            )
            .await
            .is_err()
    );
    for kept in [&workspace, &child] {
        assert!(exporting.spaces.workspace_by_id(&kept.id).await.is_ok());
    }
}

/// The state of each queue entry of `manager` in `ids`, in their order,
/// with what holds it back.
async fn queue_states(
    manager: &Manager,
    ids: &[&QueueEntryId],
) -> Vec<(QueueState, Option<HeldBy>)> {
    let entries = manager.agents.queue_entries(manager).await.unwrap();
    (ids.iter())
        .map(|id| entries.iter().find(|entry| &entry.id == *id).unwrap())
        .map(|entry| (entry.state, entry.held_by().cloned()))
        .collect()
}

#[tokio::test]
async fn a_moving_space_starts_no_agent_until_its_move_ends() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = (exporting.create_workspace(&source_repo.id, "topic".into(), None, None, None))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let child = (exporting.spaces)
        .create_child(
            &*exporting,
            &selector,
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    // A launch outside the move takes the one slot, so the moving spaces'
    // launches wait.
    limit_globally(&exporting, 1);
    let occupant =
        (exporting.create_workspace(&source_repo.id, "occupant".into(), None, None, None))
            .await
            .unwrap();
    (exporting.agents)
        .queue_add(&*exporting, launch_in(&occupant, false))
        .await
        .unwrap();
    let mut queued = Vec::new();
    for space in [&workspace, &child] {
        let admission = (exporting.agents)
            .queue_add(&*exporting, launch_in(space, false))
            .await
            .unwrap();
        queued.push(admission.entry.unwrap().id);
    }
    let queued: Vec<_> = queued.iter().collect();

    export_moving(&exporting, &selector, source.path()).await;
    limit_globally(&exporting, 1000);
    exporting.agents.dispatch_queue(&*exporting).await.unwrap();
    let held = (QueueState::Queued, Some(HeldBy::Moving));
    assert_eq!(
        queue_states(&exporting, &queued).await,
        [held.clone(), held]
    );
    let started = exporting
        .agents
        .queue_start(&*exporting, queued[1].as_str(), false)
        .await;
    assert_eq!(
        Reason::of(&started.unwrap_err()),
        Some(Reason::MoveInProgress)
    );
    for space in [&workspace, &child] {
        let registered = (exporting.agents)
            .begin_agent_execution(&*exporting, space.id.as_str())
            .await;
        assert_eq!(
            Reason::of(&registered.unwrap_err()),
            Some(Reason::MoveInProgress)
        );
    }

    (exporting.spaces)
        .abandon_move(
            &*exporting,
            &selector,
            "it stays here",
            &MoveTicket::from("ticket".to_owned()),
        )
        .await
        .unwrap();
    exporting.agents.dispatch_queue(&*exporting).await.unwrap();
    assert_eq!(
        queue_states(&exporting, &queued).await,
        [(QueueState::Starting, None), (QueueState::Starting, None)]
    );
}

/// A move refuses, before anything stops, to take a space that a queued
/// agent staying here waits for.
#[tokio::test]
async fn a_move_refuses_to_take_a_space_a_queued_agent_here_waits_for() {
    let (source, exporting, repo, _origin) = exporter().await;
    let mut created = Vec::new();
    for name in ["blocking", "waiting"] {
        let creating = exporting.create_workspace(&repo.id, name.into(), None, None, None);
        created.push(creating.await.unwrap());
    }
    let [blocking, waiting] = <[Workspace; 2]>::try_from(created).unwrap();
    let request = crate::model::QueueRequest {
        blockers: vec![shoal_protocol::progress::Blocker::Space(
            blocking.id.to_string(),
        )],
        ..launch_in(&waiting, false)
    };
    let queued = exporting.agents.queue_add(&*exporting, request).await;
    let queued = queued.unwrap().entry.unwrap().id;

    let order = crate::transfer::MoveOrder {
        spaces: vec![blocking.id.clone()],
        destination: MoveDestination::File {
            path: source.path().join("blocking.shoal"),
        },
        recursive: true,
        keep: false,
        checkpoint: None,
        consent: None,
        check_only: false,
    };
    let caller = crate::daemon::scope::Caller::root();
    let refused = exporting
        .spaces
        .start_move(&*exporting, order, None, caller);
    let error = format!("{:#}", refused.await.err().expect("the move is refused"));
    assert!(
        error.contains("the agent queued in waiting waits for blocking"),
        "{error}"
    );
    let [(state, _)] = <[_; 1]>::try_from(queue_states(&exporting, &[&queued]).await).unwrap();
    assert_eq!(state, QueueState::Queued);
}

/// A wait queued after the move's start checked the queue, before its
/// worker recorded the move, still refuses the move, in the write that
/// would take the space.
#[tokio::test]
async fn a_move_s_record_refuses_a_wait_queued_since_its_start() {
    let (source, exporting, repo, _origin) = exporter().await;
    let mut created = Vec::new();
    for name in ["blocking", "waiting"] {
        let creating = exporting.create_workspace(&repo.id, name.into(), None, None, None);
        created.push(creating.await.unwrap());
    }
    let [blocking, waiting] = <[Workspace; 2]>::try_from(created).unwrap();
    let request = crate::model::QueueRequest {
        blockers: vec![shoal_protocol::progress::Blocker::Space(
            blocking.id.to_string(),
        )],
        ..launch_in(&waiting, false)
    };
    exporting
        .agents
        .queue_add(&*exporting, request)
        .await
        .unwrap();
    let packing = MovePacking {
        unsaved: UnsavedWork::default(),
        destination: MoveDestination::File {
            path: source.path().join("blocking.shoal"),
        },
        carrying: Carrying::Subtree,
        again: false,
        ticket: MoveTicket::generate(),
    };

    let selector = SpaceSelector::id(&blocking.id);
    let refused = (exporting.spaces)
        .export_moving_space(&*exporting, &selector, packing)
        .await;

    let Err(error) = refused else {
        panic!("the move is refused");
    };
    let error = format!("{error:#}");
    assert!(
        error.contains("the agent queued in waiting waits for blocking"),
        "{error}"
    );
    assert!(recorded(&exporting, &blocking.id).await.is_none());
}

/// A queued agent cannot start to wait for a space a move takes, which
/// the move would end here and so clear the wait.
#[tokio::test]
async fn a_queued_agent_cannot_wait_for_a_space_a_move_takes() {
    let (source, exporting, repo, _origin) = exporter().await;
    let mut created = Vec::new();
    for name in ["moving", "waiting"] {
        let creating = exporting.create_workspace(&repo.id, name.into(), None, None, None);
        created.push(creating.await.unwrap());
    }
    let [moving, waiting] = <[Workspace; 2]>::try_from(created).unwrap();
    let record = MoveRecord {
        space: moving.id.clone(),
        destination: MoveDestination::File {
            path: source.path().join("moving.shoal"),
        },
        ticket: MoveTicket::generate(),
        carrying: Carrying::Subtree,
        unsaved: UnsavedWork::All,
        phase: MovePhase::Packing,
        checkpoints: Default::default(),
        saved_before: Default::default(),
    };
    (exporting.store)
        .write(move |tx| crate::daemon::spaces::export::records::insert(tx, &record))
        .await
        .unwrap();
    let request = crate::model::QueueRequest {
        blockers: vec![shoal_protocol::progress::Blocker::Space(
            moving.id.to_string(),
        )],
        ..launch_in(&waiting, false)
    };

    let refused = exporting.agents.queue_add(&*exporting, request).await;

    let Err(error) = refused else {
        panic!("the wait is refused");
    };
    assert_eq!(
        Reason::of(&error),
        Some(Reason::MoveInProgress),
        "{error:#}"
    );
}

/// The move of the space `id` that `manager` records.
async fn recorded(manager: &Manager, id: &SpaceId) -> Option<MoveRecord> {
    let id = id.clone();
    (manager.store)
        .read(move |db| crate::daemon::spaces::export::records::read(db.state(), &id))
        .await
        .unwrap()
}

#[tokio::test]
async fn an_import_that_records_nothing_says_so() {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, _) = importer(&origin).await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);
    let (exported, _) = export_moving(&exporting, &selector, source.path()).await;
    let packaged = packaged_workspace(&exported.manifest);

    let import = SpaceImport {
        notice_sequence: Default::default(),
        threads: Vec::new(),
        files: Vec::new(),
        heard: Default::default(),
        repository: Some(crate::repository::Selector::from("no-such-repository")),
        bundle: None,
        prerequisite: None,
        watches: None,
        space: packaged.record.clone(),
        copy: false,
        session_files: Vec::new(),
        copies: Default::default(),
        recorded: Default::default(),
        claim: crate::transfer::Claim::Plain,
    };
    let error = importing
        .spaces
        .import_space(&*importing, import)
        .await
        .unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::NotImported));
    assert!(
        importing
            .spaces
            .removed_workspaces()
            .await
            .unwrap()
            .is_empty()
    );
}

/// The finishing operations `manager` runs, by the space each finishes.
fn finishing(manager: &Manager) -> Vec<SpaceId> {
    (manager.operations.running().into_iter())
        .filter(|entry| entry.kind == OperationKind::FinishMove)
        .map(|entry| entry.workspace.clone())
        .collect()
}

#[tokio::test]
async fn a_move_whose_worker_went_finishes_in_a_worker_of_its_own() {
    let (source, exporting, source_repo, _origin) = exporter().await;
    let workspace = stopped_workspace(&exporting, &source_repo).await;
    let selector = SpaceSelector::id(&workspace.id);
    export_moving(&exporting, &selector, source.path()).await;

    // A step that a claim carries, as a worker's, finishes it itself.
    let wanted = Wanted::exclusive(ClaimKind::OperationStep, [workspace.id.as_str()]);
    let held = exporting.claims.try_take(wanted).await.unwrap().unwrap();
    exporting
        .spaces
        .finish_interrupted_moves(&*exporting)
        .await
        .unwrap();
    assert!(finishing(&exporting).is_empty());

    held.release().await.unwrap();
    exporting
        .spaces
        .finish_interrupted_moves(&*exporting)
        .await
        .unwrap();
    // A pass while the finishing worker runs starts no other.
    exporting
        .spaces
        .finish_interrupted_moves(&*exporting)
        .await
        .unwrap();
    assert_eq!(finishing(&exporting), std::slice::from_ref(&workspace.id));
}
