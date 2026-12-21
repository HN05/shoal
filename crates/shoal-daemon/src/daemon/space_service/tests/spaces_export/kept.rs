//! The hub's packages of an intermittent machine's spaces: a space keeps
//! running while its package is written, and another machine continues it
//! from the package under its ID; the machine then retires its copy.
use super::transfer::{exporter, importer};
use crate::daemon::scope::Caller;
use crate::{
    daemon::{restore::PackageInput, test_support},
    model::Space,
    transfer::{PackageImport, PackageSource},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::Retirement;
use shoal_protocol::item_numbers::ItemNumber;
use shoal_protocol::progress::{Blocker, PlanStep, ProgressChange, StepNumber, StepState};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::ThreadNumber;

#[tokio::test]
async fn a_handed_over_chat_keeps_its_id_and_its_space_and_step_blockers() {
    let (_source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, _) = importer(&origin).await;
    let plan = test_support::chat(&exporting, "plan", "chat", Some(&source_repo), None).await;
    let base = test_support::chat(&exporting, "base", "chat", Some(&source_repo), None).await;
    let selector = SpaceSelector::id(&plan.id);
    let step = PlanStep {
        key: Some("1".into()),
        name: "Test".into(),
        state: StepState::Active,
    };
    let add = |step| ProgressChange::AddBlocker {
        blocker: Blocker::Space(base.id.to_string()),
        step,
        reason: "Waiting for the API".into(),
    };
    for change in [
        ProgressChange::Steps(vec![step]),
        add(None),
        add(Some(StepNumber::at(0))),
    ] {
        exporting
            .spaces
            .set_progress(&*exporting, &selector, change)
            .await
            .unwrap();
    }
    let space = space(&exporting, &plan.id).await;
    let imported = hand_over(&exporting, &importing, &space).await;
    assert_eq!(imported.id, plan.id);
    let restored = imported.progress.unwrap();
    assert!(restored.blocked(), "{restored:?}");
    assert_eq!(Some(restored), space.progress);
    let rename = ProgressChange::StepChanged {
        key: "1".into(),
        name: Some("Verify".into()),
        state: None,
        removed: false,
    };
    let plan = importing
        .spaces
        .set_progress(&*importing, &selector, rename)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(plan.steps[0].name, "Verify");
    assert_eq!(plan.steps[0].blockers[0].target, base.id.as_str());
}

async fn hand_over(
    exporting: &crate::daemon::Manager,
    importing: &crate::daemon::Manager,
    space: &Space,
) -> Space {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("space.shoal");
    exporting
        .spaces
        .write_kept_package(exporting, space, file.clone())
        .await
        .unwrap();
    assert!(
        exporting
            .spaces
            .find_space(&space.id)
            .await
            .unwrap()
            .is_some()
    );
    import_kept(importing, file).await
}

async fn import_kept(importing: &crate::daemon::Manager, file: std::path::PathBuf) -> Space {
    let import = PackageImport {
        package: PackageSource::File(file.clone()),
        parent: None,
        repository: None,
        sessions: None,
        claim: crate::transfer::Claim::Plain,
    };
    let input = PackageInput::File(file);
    let imported = importing
        .spaces
        .import_package(importing, &import, input, Caller::root())
        .await
        .unwrap();
    if let Some(launch) = imported.restored.removed.launch {
        assert_eq!(launch.failed, None);
    }
    imported.restored.space
}

/// A workspace whose launch waited in the queue, imported on another
/// machine from its kept package without a resume.
struct Imported {
    _source: tempfile::TempDir,
    _target: tempfile::TempDir,
    directory: tempfile::TempDir,
    importing: std::sync::Arc<crate::daemon::Manager>,
    fix: SpaceId,
    base: SpaceId,
}

/// The prompt of the launch the queue holds back on each machine, as a
/// hand-over holds it, so neither starts the agent.
const PROMPT: &str = "Fix the login";
const DEPENDENCY: &str = "https://forge.example/team/repo/pulls/7";

async fn imported_with_launch() -> Imported {
    let (_source, exporting, repo, origin) = exporter().await;
    let (_target, importing, _) = importer(&origin).await;
    let agent = "[agents.profiles.fake]\ncommand = ['true']\n";
    test_support::configure(&exporting, agent).await;
    test_support::configure(&importing, agent).await;
    let base = test_support::chat(&exporting, "base", "chat", Some(&repo), None).await;
    hand_over(&exporting, &importing, &base).await;
    exporting.agents.suspend_queue(true).await;
    importing.agents.suspend_queue(true).await;
    let fix = exporting
        .create_workspace(repo.id.clone(), "fix".into(), None, None, None)
        .await
        .unwrap();
    let launch = crate::protocol::operations::QueuedLaunch {
        prompt: Some(PROMPT.into()),
        ..crate::protocol::operations::QueuedLaunch::new("fake".into())
    };
    let space = space(&exporting, &fix.id).await;
    let blockers = shoal_daemon_base::blockers::WorkerBlockers {
        named: vec![Blocker::Space(base.id.to_string())],
        assignments: vec![vec![Blocker::Pr(DEPENDENCY.parse().unwrap())]],
    };
    (exporting.agents)
        .queue_start_agent(&*exporting, (&space, false), launch, (None, blockers))
        .await
        .unwrap();
    hand_over(&exporting, &importing, &space).await;
    Imported {
        _source,
        _target,
        directory: tempfile::tempdir().unwrap(),
        importing,
        fix: fix.id,
        base: base.id,
    }
}

/// The prompt of the launch `record` keeps.
fn kept_prompt(record: &crate::model::RemovedSpace) -> Option<&str> {
    let kept = record.launch.as_ref()?;
    kept.start.launch.prompt.as_deref()
}

#[tokio::test]
async fn a_handover_preserves_space_and_assignment_blockers_on_resume() {
    let imported = imported_with_launch().await;
    let (importing, fix) = (&imported.importing, &imported.fix);
    let kept = importing.agents.failed_launch_of(fix).await.unwrap();
    let kept = kept.expect("the carried launch waits for its resume");
    assert_eq!(kept.agent.name(), "fake");
    // Nothing starts it before the resume of the space's agents.
    let entries = importing.agents.queue_entries(&**importing).await.unwrap();
    let waiting = (entries.iter())
        .filter(|entry| entry.space_id.as_ref() == Some(fix))
        .filter(|entry| entry.state != shoal_protocol::state::QueueState::Failed);
    assert_eq!(waiting.count(), 0, "{entries:?}");
    let queued = importing
        .agents
        .retry_failed_launch(
            &**importing,
            &kept.id,
            shoal_protocol::protocol::RetryStart::Queued,
        )
        .await
        .unwrap();
    let resumed = shoal_agents::queue::kept_launches::read(&importing.store.state(), fix)
        .unwrap()
        .unwrap();
    assert_eq!(resumed.assignment_blockers, [vec![DEPENDENCY]]);
    assert!(
        queued.blockers.iter().any(|blocker| blocker == DEPENDENCY),
        "{queued:?}"
    );
    assert!(
        queued
            .blockers
            .contains(&format!("base ({})", imported.base)),
        "{queued:?}"
    );
}

/// A move of a space whose carried launch waits for its resume carries it
/// on.
#[tokio::test]
async fn a_move_carries_a_launch_waiting_for_its_resume() {
    let imported = imported_with_launch().await;
    let file = imported.directory.path().join("moved.shoal");
    let selector = SpaceSelector::id(&imported.fix);
    let carrying = crate::transfer::Carrying::default();
    let all = crate::removal::UnsavedWork::All;
    let moving = test_support::move_to_file(&imported.importing, &selector, all, file, &carrying);
    let (moved, _) = moving.await.unwrap();
    assert_eq!(kept_prompt(&moved.manifest.space.record), Some(PROMPT));
}

/// The removal of a space whose carried launch waits for its resume keeps
/// the launch in its record, for its restore to resume.
#[tokio::test]
async fn a_removal_keeps_a_launch_waiting_for_its_resume() {
    let imported = imported_with_launch().await;
    let (importing, fix) = (&imported.importing, &imported.fix);
    let selector = SpaceSelector::id(fix);
    (importing.spaces.remove_selected(
        &**importing,
        &selector,
        crate::removal::UnsavedWork::All,
        crate::removal::InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let removed = importing.spaces.removed_spaces().await.unwrap();
    let record = (removed.iter())
        .find(|removed| &removed.space_id == fix)
        .unwrap();
    assert_eq!(kept_prompt(record), Some(PROMPT));
}

/// A copy of a space whose launch waits leaves the launch to the original,
/// so the task starts once.
#[tokio::test]
async fn a_copy_leaves_the_waiting_launch_to_the_original() {
    let imported = imported_with_launch().await;
    let importing = &imported.importing;
    let file = imported.directory.path().join("copy.shoal");
    let selector = SpaceSelector::id(&imported.fix);
    let carrying = crate::transfer::Carrying::default();
    let copying = (importing.spaces).copy_space(&**importing, &selector, None, file, &carrying);
    let copy = copying.await.unwrap();
    assert_eq!(kept_prompt(&copy.manifest.space.record), None);
}

#[tokio::test]
async fn a_retired_chat_keeps_its_agent_s_session_in_its_removal_record() {
    let (_source, manager, repo, _) = exporter().await;
    let plan = test_support::chat(&manager, "plan", "chat", Some(&repo), None).await;
    test_support::report_session(&manager, &plan.id, "plan-session").await;
    let space = space(&manager, &plan.id).await;
    let retiring = manager.spaces.retire_space(&*manager, &space, false);
    let Retirement::Retired(retired) = retiring.await.unwrap() else {
        panic!("a move kept the chat");
    };
    let opens = retired.opens;
    assert!(manager.spaces.find_space(&plan.id).await.unwrap().is_none());
    let removed = (manager.spaces.removed_spaces().await.unwrap().into_iter())
        .find(|removed| removed.space_id == plan.id)
        .unwrap();
    assert!(!removed.saved_no_session());
    // A chat is no copy's source, so what opens its work is its session.
    assert!(opens.contains("plan-session"), "{opens}");
}

/// The space `id` here.
async fn space(manager: &crate::daemon::Manager, id: &SpaceId) -> Space {
    manager.spaces.find_space(id).await.unwrap().unwrap()
}

#[tokio::test]
async fn import_preserves_pending_completion_changes_until_the_new_owner_finishes()
-> anyhow::Result<()> {
    moved_notices(shoal_protocol::threads::CloseCause::Completion).await
}

#[tokio::test]
async fn removal_after_a_move_applies_a_pending_undo_before_closing_threads() -> anyhow::Result<()>
{
    moved_notices(shoal_protocol::threads::CloseCause::Removal).await
}

async fn moved_notices(cause: shoal_protocol::threads::CloseCause) -> anyhow::Result<()> {
    use crate::removal::{InspectionPolicy, UnsavedWork};
    use shoal_hub::test_support::{deliver, held_calls, send_outbox};
    use shoal_protocol::{
        assignments::Done,
        files::Attacher,
        hub::link::Reply,
        threads::{CloseCause, Outcome},
    };

    let (_a, first) = test_support::manager().await;
    let (_b, next) = test_support::manager().await;
    let (_c, receiver) = test_support::manager().await;
    let writer = test_support::chat(&first, "writer", "chat", None, None).await;
    let selector = SpaceSelector::id(&writer.id);
    test_support::away_on_offline_machine(&first, None).await;
    first
        .spaces
        .mark_space_done(&*first, &selector, Done::default(), &Attacher::User)
        .await?;
    first.spaces.undo_space_done(&*first, &selector).await?;
    test_support::away_on_offline_machine(&next, None).await;
    let transferred = hand_over(&first, &next, &writer).await;
    assert_eq!(transferred.id, writer.id);

    let number = receiver
        .store
        .write(move |tx| {
            let space = shoal_store::test_support::seeds::chat(tx, &writer)?;
            let number = ItemNumber { space, item: 1 };
            shoal_coordination::test_support::thread(tx, &writer.id, number)?;
            Ok(ThreadNumber::Full(number))
        })
        .await?;
    match cause {
        CloseCause::Completion => {
            next.spaces
                .mark_space_done(&*next, &selector, Done::default(), &Attacher::User)
                .await?;
        }
        CloseCause::Removal => {
            next.spaces
                .remove_selected(
                    &*next,
                    &selector,
                    UnsavedWork::All,
                    InspectionPolicy::GitOnly,
                )
                .await?;
            next.spaces
                .restore_space(&*next, &selector, None, Caller::root())
                .await?;
        }
    }
    send_outbox(&next.hub, &*next).await;
    send_outbox(&first.hub, &*first).await;
    let older = held_calls(&first.store.state());
    let newer = held_calls(&next.store.state());
    let [(_, close), (_, undo)] = older.as_slice() else {
        panic!("{older:?}");
    };
    let completed = Some(CloseCause::Completion);
    let removed = Some(CloseCause::Removal);
    let deliveries = match (cause, newer.as_slice()) {
        (CloseCause::Completion, [(_, import), (_, done)]) => [
            (import, None),
            (close, completed),
            (import, completed),
            (undo, None),
            (done, completed),
            (undo, completed),
        ],
        (CloseCause::Removal, [(_, import), (_, remove), (_, restore)]) => [
            (close, completed),
            (import, completed),
            (remove, removed),
            (undo, removed),
            (restore, None),
            (remove, None),
        ],
        _ => panic!("{cause:?}: {newer:?}"),
    };
    for (change, expected) in deliveries {
        let reply = deliver(&receiver.hub, &*receiver, change.clone()).await?;
        assert!(matches!(reply, Reply::Delivered), "{reply:?}");
        let thread = receiver
            .coordination
            .thread(&*receiver, Caller::root(), number)
            .await?;
        assert_eq!(
            thread.resolution.map(|r| r.outcome),
            expected.map(|cause| Outcome::Closed { cause })
        );
    }
    Ok(())
}

#[tokio::test]
async fn the_importing_machine_applies_the_carried_undo_before_local_removal() -> anyhow::Result<()>
{
    use crate::removal::{InspectionPolicy, UnsavedWork};
    use shoal_hub::test_support::{deliver, held_calls, send_outbox};
    use shoal_protocol::{
        assignments::Done,
        files::Attacher,
        hub::link::Reply,
        threads::{CloseCause, Outcome},
    };

    let (_a, first) = test_support::manager().await;
    let (_b, next) = test_support::manager().await;
    let writer = test_support::chat(&first, "writer", "chat", None, None).await;
    let number = local_thread(&next, writer.id.clone()).await?;
    let thread = || next.coordination.thread(&*next, Caller::root(), number);
    let selector = SpaceSelector::id(&writer.id);
    test_support::away_on_offline_machine(&first, None).await;
    first
        .spaces
        .mark_space_done(&*first, &selector, Done::default(), &Attacher::User)
        .await?;
    first.spaces.undo_space_done(&*first, &selector).await?;
    send_outbox(&first.hub, &*first).await;
    let pending = held_calls(&first.store.state());
    let [(_, close), (_, undo)] = pending.as_slice() else {
        panic!("{pending:?}")
    };
    let reply = deliver(&next.hub, &*next, close.clone()).await?;
    assert!(matches!(reply, Reply::Delivered), "{reply:?}");
    assert_eq!(
        thread().await?.resolution.map(|r| r.outcome),
        Some(Outcome::Closed {
            cause: CloseCause::Completion
        })
    );

    hand_over(&first, &next, &writer).await;
    assert_eq!(thread().await?.resolution, None);
    next.spaces
        .remove_selected(
            &*next,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await?;
    let reply = deliver(&next.hub, &*next, undo.clone()).await?;
    assert!(matches!(reply, Reply::Delivered), "{reply:?}");
    assert_eq!(
        thread().await?.resolution.map(|r| r.outcome),
        Some(Outcome::Closed {
            cause: CloseCause::Removal
        })
    );
    next.spaces
        .restore_space(&*next, &selector, None, Caller::root())
        .await?;
    assert_eq!(thread().await?.resolution, None);
    Ok(())
}

async fn local_thread(
    next: &std::sync::Arc<crate::daemon::Manager>,
    holder: SpaceId,
) -> anyhow::Result<ThreadNumber> {
    let local = test_support::chat(next, "local", "chat", None, None).await;
    next.store
        .write(move |tx| {
            let number = ItemNumber {
                space: local.number,
                item: 1,
            };
            shoal_coordination::test_support::waiting_thread(tx, &local.id, &holder, number)?;
            Ok(ThreadNumber::Full(number))
        })
        .await
}

#[tokio::test]
async fn import_reopens_local_removal_closures_before_applying_a_carried_completion()
-> anyhow::Result<()> {
    use crate::removal::{InspectionPolicy, UnsavedWork};
    use shoal_hub::test_support::{deliver, held_calls, send_outbox};
    use shoal_protocol::{
        assignments::Done,
        files::Attacher,
        hub::link::Reply,
        threads::{CloseCause, Outcome},
    };

    let (_a, first) = test_support::manager().await;
    let (_b, next) = test_support::manager().await;
    let writer = test_support::chat(&first, "writer", "chat", None, None).await;
    let number = local_thread(&next, writer.id.clone()).await?;
    let thread = || next.coordination.thread(&*next, Caller::root(), number);
    let selector = SpaceSelector::id(&writer.id);
    test_support::away_on_offline_machine(&first, None).await;
    first
        .spaces
        .remove_selected(
            &*first,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await?;
    first
        .spaces
        .restore_space(&*first, &selector, None, Caller::root())
        .await?;
    first
        .spaces
        .mark_space_done(&*first, &selector, Done::default(), &Attacher::User)
        .await?;
    send_outbox(&first.hub, &*first).await;
    let pending = held_calls(&first.store.state());
    let [(_, remove), (_, restore), (_, done)] = pending.as_slice() else {
        panic!("{pending:?}")
    };
    let reply = deliver(&next.hub, &*next, remove.clone()).await?;
    assert!(matches!(reply, Reply::Delivered), "{reply:?}");
    assert_eq!(
        thread().await?.resolution.map(|r| r.outcome),
        Some(Outcome::Closed {
            cause: CloseCause::Removal
        })
    );

    hand_over(&first, &next, &writer).await;
    let completed = Some(Outcome::Closed {
        cause: CloseCause::Completion,
    });
    assert_eq!(thread().await?.resolution.map(|r| r.outcome), completed);
    for delayed in [restore, done] {
        let reply = deliver(&next.hub, &*next, delayed.clone()).await?;
        assert!(matches!(reply, Reply::Delivered), "{reply:?}");
        assert_eq!(thread().await?.resolution.map(|r| r.outcome), completed);
    }
    Ok(())
}

#[tokio::test]
async fn restoring_a_retained_record_follows_the_new_owners_removal() -> anyhow::Result<()> {
    restore_retained(false).await
}

#[tokio::test]
async fn an_offline_restore_follows_the_removal_before_the_former_owner_hears_of_it()
-> anyhow::Result<()> {
    restore_retained(true).await
}

async fn restore_retained(offline: bool) -> anyhow::Result<()> {
    use crate::removal::{InspectionPolicy, UnsavedWork};
    use shoal_hub::test_support::{deliver, held_calls, send_outbox};
    use shoal_protocol::{
        hub::link::Reply,
        threads::{CloseCause, Outcome},
    };

    let (_a, first) = test_support::manager().await;
    let (_b, next) = test_support::manager().await;
    let (_c, receiver) = test_support::manager().await;
    let writer = test_support::chat(&first, "writer", "chat", None, None).await;
    let selector = SpaceSelector::id(&writer.id);
    let number = local_thread(&receiver, writer.id.clone()).await?;
    let thread = || {
        receiver
            .coordination
            .thread(&*receiver, Caller::root(), number)
    };
    if !offline {
        test_support::away_on_offline_machine(&first, None).await;
    }
    test_support::away_on_offline_machine(&next, None).await;
    hand_over(&first, &next, &writer).await;
    next.hub.report_own_snapshot(&*next).await?;
    first.spaces.retire_space(&*first, &writer, false).await?;
    next.spaces
        .remove_selected(
            &*next,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await?;
    next.hub.report_own_snapshot(&*next).await?;
    send_outbox(&next.hub, &*next).await;
    let pending = held_calls(&next.store.state());
    let [(_, import), (_, removal)] = pending.as_slice() else {
        panic!("{pending:?}")
    };
    for machine in [&receiver, &first] {
        if offline && std::sync::Arc::ptr_eq(machine, &first) {
            continue;
        }
        for notice in [import, removal] {
            let reply = deliver(&machine.hub, &**machine, notice.clone()).await?;
            assert!(matches!(reply, Reply::Delivered), "{reply:?}");
        }
    }
    assert_eq!(
        thread().await?.resolution.map(|r| r.outcome),
        Some(Outcome::Closed {
            cause: CloseCause::Removal
        })
    );

    if offline {
        first
            .store
            .write(|tx| {
                let hub = (
                    "https://hub.example.com",
                    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                );
                shoal_hub::test_support::save_membership(tx, "desk", "desk", hub)
            })
            .await?;
    }
    first
        .spaces
        .restore_space(&*first, &selector, None, Caller::root())
        .await?;
    let pending = if offline {
        use shoal_hub::test_support::{report_restores, submit_next};
        let desk = shoal_ids::member_ids::MemberId::from("desk");
        assert!(submit_next(&next.hub, &first.hub, &desk).await?.is_none());
        report_restores(&next.hub, &*next, &first.hub, &desk).await?;
        let reply = submit_next(&next.hub, &first.hub, &desk).await?;
        assert!(matches!(reply, Some(Reply::Delivered)), "{reply:?}");
        held_calls(&next.store.state())
            .into_iter()
            .filter(|(member, _)| *member != desk)
            .collect()
    } else {
        send_outbox(&first.hub, &*first).await;
        held_calls(&first.store.state())
    };
    let [(_, restore)] = pending.as_slice() else {
        panic!("{pending:?}")
    };
    for notice in [restore, removal] {
        let reply = deliver(&receiver.hub, &*receiver, notice.clone()).await?;
        assert!(matches!(reply, Reply::Delivered), "{reply:?}");
        assert_eq!(thread().await?.resolution, None);
    }
    Ok(())
}

#[tokio::test]
async fn exporting_before_confirmation_preserves_the_importers_undo() -> anyhow::Result<()> {
    use shoal_hub::test_support::{
        deliver, held_calls, join_stand_in, report_restores, send_outbox,
    };
    use shoal_protocol::{
        assignments::Done,
        files::Attacher,
        hub::{
            link::{Call, Reply},
            notices::{NoticeId, NoticeSequence},
        },
        threads::{CloseCause, Outcome},
    };
    use std::sync::{Arc, Mutex};
    let (directory, first) = test_support::manager().await;
    let (_b, next) = test_support::manager().await;
    let (_c, receiver) = test_support::manager().await;
    let writer = test_support::chat(&first, "writer", "chat", None, None).await;
    let selector = SpaceSelector::id(&writer.id);
    let number = local_thread(&receiver, writer.id.clone()).await?;
    let thread = || {
        receiver
            .coordination
            .thread(&*receiver, Caller::root(), number)
    };
    let file = directory.path().join("pending.shoal");
    export_unconfirmed(&first, &writer, file.clone()).await?;

    test_support::away_on_offline_machine(&next, None).await;
    next.store
        .write(|tx| {
            shoal_hub::notices::continue_sequence(
                tx,
                true,
                &SpaceId::from("earlier"),
                NoticeSequence {
                    issued: 10,
                    ..Default::default()
                },
            )
        })
        .await?;
    let desk = shoal_ids::member_ids::MemberId::from("desk");
    report_restores(&next.hub, &*next, &first.hub, &desk).await?;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let saved = sent.clone();
    let _link = join_stand_in(&first.hub, "desk", move |call| {
        if let Call::SubmitNotice {
            member: Some(sender),
            number: Some(number),
            notice,
        } = call
        {
            let id = NoticeId { sender, number };
            saved
                .lock()
                .unwrap()
                .push(Call::DeliverNotice { id, notice });
        }
        Reply::Delivered
    })
    .await;
    send_outbox(&first.hub, &*first).await;
    let sent = sent.lock().unwrap().clone();
    let [_, close] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    import_kept(&next, file).await;
    next.spaces
        .mark_space_done(&*next, &selector, Done::default(), &Attacher::User)
        .await?;
    next.spaces.undo_space_done(&*next, &selector).await?;
    send_outbox(&next.hub, &*next).await;
    let held = held_calls(&next.store.state());
    let [(_, import), (_, done), (_, undo)] = held.as_slice() else {
        panic!("{held:?}")
    };
    for call in [close, import, done] {
        deliver(&receiver.hub, &*receiver, call.clone()).await?;
        assert_eq!(
            thread().await?.resolution.map(|r| r.outcome),
            Some(Outcome::Closed {
                cause: CloseCause::Completion
            })
        );
    }
    for call in [undo, close] {
        deliver(&receiver.hub, &*receiver, call.clone()).await?;
        assert_eq!(thread().await?.resolution, None);
    }
    Ok(())
}

async fn export_unconfirmed(
    first: &crate::daemon::Manager,
    writer: &Space,
    file: std::path::PathBuf,
) -> anyhow::Result<()> {
    use shoal_hub::test_support::save_membership;
    use shoal_protocol::{assignments::Done, files::Attacher};
    let selector = SpaceSelector::id(&writer.id);
    first.spaces.retire_space(first, writer, false).await?;
    first
        .store
        .write(|tx| {
            let hub = (
                "https://hub.example.com",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            );
            save_membership(tx, "desk", "desk", hub)
        })
        .await?;
    first
        .spaces
        .restore_space(first, &selector, None, Caller::root())
        .await?;
    first
        .spaces
        .mark_space_done(first, &selector, Done::default(), &Attacher::User)
        .await?;
    let current = space(first, &writer.id).await;
    first
        .spaces
        .write_kept_package(first, &current, file)
        .await?;

    Ok(())
}

#[tokio::test]
async fn a_deferred_completion_with_the_same_number_as_a_removal_closes_imported_threads()
-> anyhow::Result<()> {
    use shoal_hub::test_support::{deliver, join_stand_in, report_restores};
    use shoal_ids::member_ids::MemberId;
    use shoal_protocol::{
        hub::{
            link::{Call, Reply},
            notices::{Notice, NoticeId, ThreadChange},
        },
        threads::{CloseCause, Outcome},
    };

    let (directory, first) = test_support::manager().await;
    let (_b, next) = test_support::manager().await;
    let (_c, hub) = test_support::manager().await;
    let writer = test_support::chat(&first, "writer", "chat", None, None).await;
    let file = directory.path().join("pending.shoal");
    export_unconfirmed(&first, &writer, file.clone()).await?;
    let exported = shoal_hub::notices::sequence(&first.store.state(), &writer.id);
    let previous = exported.completion.unwrap();
    let number = local_thread(&next, writer.id.clone()).await?;
    let thread = || next.coordination.thread(&*next, Caller::root(), number);
    let change = |number, change| Call::DeliverNotice {
        id: NoticeId {
            sender: MemberId::from("desk"),
            number,
        },
        notice: Notice::Threads {
            opener: writer.id.clone(),
            order: None,
            change,
        },
    };
    let removal = change(
        previous.number(),
        ThreadChange::Removed { completion: None },
    );
    deliver(&next.hub, &*next, removal).await?;
    assert_eq!(
        thread().await?.resolution.map(|r| r.outcome),
        Some(Outcome::Closed {
            cause: CloseCause::Removal
        })
    );

    import_kept(&next, file).await;
    let completed = Some(Outcome::Closed {
        cause: CloseCause::Completion,
    });
    assert_eq!(thread().await?.resolution.map(|r| r.outcome), completed);

    test_support::away_on_offline_machine(&hub, None).await;
    hub.store
        .write(|tx| {
            shoal_hub::test_support::record_machine(
                tx,
                "laptop",
                "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE",
            )
        })
        .await?;
    let _link = join_stand_in(&next.hub, "laptop", |call| panic!("{call:?}")).await;
    report_restores(&hub.hub, &*hub, &next.hub, &MemberId::from("laptop")).await?;
    let confirmed = shoal_hub::notices::sequence(&next.store.state(), &writer.id);
    let order = confirmed.completion.unwrap().number();
    assert!(order > previous.number(), "{confirmed:?}");
    let reply = deliver(&next.hub, &*next, change(order, ThreadChange::Completed)).await?;
    assert!(matches!(reply, Reply::Delivered), "{reply:?}");
    assert_eq!(thread().await?.resolution.map(|r| r.outcome), completed);
    Ok(())
}

#[tokio::test]
async fn a_returning_chat_replaces_the_former_owners_divergent_completion() -> anyhow::Result<()> {
    use crate::removal::{InspectionPolicy, UnsavedWork};
    use shoal_protocol::{
        assignments::Done,
        files::Attacher,
        hub::notices::CompletionNotice,
        threads::{CloseCause, Outcome},
    };
    let (_a, first) = test_support::manager().await;
    let (_b, next) = test_support::manager().await;
    let writer = test_support::chat(&first, "writer", "chat", None, None).await;
    let selector = SpaceSelector::id(&writer.id);
    let number = local_thread(&first, writer.id.clone()).await?;
    let thread = || first.coordination.thread(&*first, Caller::root(), number);
    let imported = hand_over(&first, &next, &writer).await;
    for _ in 0..2 {
        first
            .spaces
            .mark_space_done(&*first, &selector, Done::default(), &Attacher::User)
            .await?;
        first.spaces.undo_space_done(&*first, &selector).await?;
    }
    first
        .spaces
        .mark_space_done(&*first, &selector, Done::default(), &Attacher::User)
        .await?;
    first.spaces.retire_space(&*first, &writer, false).await?;
    assert_eq!(
        thread().await?.resolution.map(|r| r.outcome),
        Some(Outcome::Closed {
            cause: CloseCause::Completion
        })
    );
    next.spaces
        .mark_space_done(&*next, &selector, Done::default(), &Attacher::User)
        .await?;
    next.spaces.undo_space_done(&*next, &selector).await?;
    let sequence = |manager: &crate::daemon::Manager| {
        shoal_hub::notices::sequence(&manager.store.state(), &writer.id)
    };
    let divergent = sequence(&first);
    let carried = sequence(&next);
    assert!(
        matches!(carried.completion, Some(CompletionNotice::Undone(_))),
        "{carried:?}"
    );
    assert!(
        divergent.issued > carried.issued,
        "{divergent:?} {carried:?}"
    );
    hand_over(&next, &first, &imported).await;
    assert_eq!(thread().await?.resolution, None);
    assert!(sequence(&first).issued > divergent.issued);
    first
        .spaces
        .remove_selected(
            &*first,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await?;
    assert_eq!(sequence(&first).completion, carried.completion);
    assert_eq!(
        thread().await?.resolution.map(|r| r.outcome),
        Some(Outcome::Closed {
            cause: CloseCause::Removal
        })
    );
    first
        .spaces
        .restore_space(&*first, &selector, None, Caller::root())
        .await?;
    assert_eq!(thread().await?.resolution, None);
    Ok(())
}
