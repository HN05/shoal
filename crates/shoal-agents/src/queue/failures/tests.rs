use shoal_store::agent_queue::EntryState;
use shoal_store::test_support::{migrated_with, seeds};

use super::*;

/// Record a launch `a` waiting in a chat, returning the chat.
fn waiting_in_chat(db: &Write<'_>) -> SpaceId {
    let chat = shoal_protocol::test_support::chat("talk", None, "talk", "/root".as_ref());
    seeds::chat(db, &chat).unwrap();
    let entry = crate::queue::store::seeds::QueueEntry {
        space: Some(chat.id.clone()),
        ..crate::queue::store::seeds::QueueEntry::new("a", QueueKind::Launch, EntryState::Queued)
    };
    crate::queue::store::seeds::queue_entry(db, &entry).unwrap();
    chat.id
}

/// The launch the removal record of `space` would keep.
fn kept_by_record(db: &Write<'_>, space: &SpaceId) -> Option<KeptLaunch> {
    crate::queue::kept_launches::read(&db.state(), space).unwrap()
}

fn state(db: &Write<'_>, id: &str) -> Option<QueueState> {
    crate::queue::store::seeds::entry(&db.state(), id, |entry| entry.state()).ok()
}

/// A move recorded after the pass read the queue keeps the launch it
/// found unadmittable waiting.
#[test]
fn a_launch_whose_space_a_move_took_since_the_pass_keeps_waiting() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = waiting_in_chat(&db);
    let moving = std::collections::HashSet::from([chat]);

    let (failed, _) = end_waiting(&db, &"a".into(), "never", &moving).unwrap();

    assert!(failed.is_none());
    assert_eq!(state(&db, "a"), Some(QueueState::Queued));
}

#[test]
fn a_waiting_launch_that_never_starts_leaves_the_queue_as_failed() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = waiting_in_chat(&db);

    let (failed, _) =
        end_waiting(&db, &"a".into(), "never", &std::collections::HashSet::new()).unwrap();

    assert_eq!(failed.map(|failed| failed.space), Some(Some(chat)));
    assert_eq!(state(&db, "a"), None);
}

/// A launch set aside as its space leaves this machine leaves the queue
/// and stays what each later package of the space carries, unlike a launch
/// that failed.
#[test]
fn a_launch_set_aside_as_its_space_leaves_stays_carried() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = waiting_in_chat(&db);
    let kind = crate::state::BlockerKind::Space;
    crate::queue::blockers::records::add(&db, &"a".into(), kind, "dependency");
    let carried = kept_by_record(&db, &chat).unwrap();
    assert_eq!(
        carried.blockers,
        [LaunchBlocker::Space {
            space: "dependency".into()
        }]
    );

    let _wakes = set_waiting_aside(&db, &chat).unwrap();

    assert_eq!(state(&db, "a"), None);
    assert_eq!(kept_by_record(&db, &chat), Some(carried));
}

/// A launch that failed goes with its space as failed, so the space shows
/// it wherever it opens.
#[test]
fn a_launch_that_failed_is_kept_with_its_error() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = waiting_in_chat(&db);

    let (_, _wakes) =
        end_waiting(&db, &"a".into(), "never", &std::collections::HashSet::new()).unwrap();

    let kept = kept_by_record(&db, &chat).map(|kept| kept.failed);
    assert_eq!(kept, Some(Some("never".to_owned())));
}

/// A launch the record kept failed stays failed here, with its error.
#[test]
fn a_kept_failed_launch_stays_failed() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = waiting_in_chat(&db);
    let start = kept_by_record(&db, &chat).unwrap();
    let _wakes = set_waiting_aside(&db, &chat).unwrap();
    let kept = KeptLaunch {
        failed: Some("never".to_owned()),
        ..start
    };

    keep_carried(&db, &chat, &kept, Default::default()).unwrap();

    assert_eq!(kept_by_record(&db, &chat), Some(kept));
}

/// A launch another machine carried with its space waits for its resume
/// here, and the space's next package carries it on.
#[test]
fn a_carried_launch_waiting_for_its_resume_stays_carried() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = waiting_in_chat(&db);
    let kept = kept_by_record(&db, &chat).unwrap();
    let _wakes = set_waiting_aside(&db, &chat).unwrap();

    let targets = [
        "https://forge.example/team/repo/issues/3",
        "https://forge.example/team/repo/issues/4",
    ];
    let kept = KeptLaunch {
        blockers: targets
            .map(|url| LaunchBlocker::Item(url.parse().unwrap()))
            .into(),
        assignment_blockers: targets.iter().map(|url| vec![url.to_string()]).collect(),
        ..kept
    };
    let encoded = serde_json::to_vec(&kept).unwrap();
    let decoded = serde_json::from_slice(&encoded).unwrap();
    keep_carried(&db, &chat, &decoded, Default::default()).unwrap();
    let state = db.state();
    let failed = stored::of_space(&state, &chat).unwrap();
    let launch = failed_launch(failed).unwrap();
    assert_eq!(launch.request.assignment_blockers, kept.assignment_blockers);

    assert_eq!(kept_by_record(&db, &chat), Some(kept));
}

#[tokio::test]
async fn retrying_a_failed_launch_settles_before_waking_admission() -> Result<()> {
    let f = crate::stand_in::Fixture::new().await;
    let space = f.workspace("retry").await.id;
    let records = f.agents.records.clone();
    let removals = f.agents.removals.clone();
    let alerting = f.agents.alerting().await;
    f.agents
        .store
        .write(move |tx| {
            use crate::queue::store::seeds::{QueueEntry, queue_entry};
            let mut entry = QueueEntry::new("retry", QueueKind::Launch, EntryState::Starting);
            entry.space = Some(space.clone());
            queue_entry(tx, &entry)?;
            assert_ne!(
                fail_start(tx, &alerting, &entry.id, "failed")?,
                FollowUps::default()
            );
            let (new, effects) = requeue(tx, &entry.id, &*records, &*removals)?;
            assert_ne!(new, entry.id);
            assert_eq!(
                effects,
                FollowUps::settle(&space).and(FollowUps::wake_queue())
            );
            Ok(())
        })
        .await
}
