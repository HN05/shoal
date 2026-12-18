use super::*;
use crate::stand_in::Fixture;

#[tokio::test]
async fn the_last_sequence_number_holds_after_the_newest_entry_leaves() {
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await;
    let id = repo.id.clone();
    let (before, after) = (fixture.agents.store)
        .write(move |db| {
            let gone = super::seeds::QueueEntry {
                repository: Some(id.clone()),
                ..super::seeds::QueueEntry::new("gone", QueueKind::Launch, EntryState::Queued)
            };
            super::seeds::queue_entry(db, &gone)?;
            let before = last_number(&db.state());
            record::remove(db, &gone.id);
            Ok((before, last_number(&db.state())))
        })
        .await
        .unwrap();
    assert!(before > 0);
    assert_eq!(after, before);
}

#[tokio::test]
async fn work_that_arrived_at_a_time_waits_behind_the_entries_queued_by_then() {
    let fixture = Fixture::new().await;
    let numbers = (fixture.agents.store)
        .write(move |db| {
            let mut numbers = Vec::new();
            for (name, seconds) in [("earlier", 100), ("later", 300)] {
                let entry = super::seeds::QueueEntry {
                    created_at: crate::time::UnixTime::from_seconds(seconds),
                    ..super::seeds::QueueEntry::new(name, QueueKind::Launch, EntryState::Queued)
                };
                super::seeds::queue_entry(db, &entry)?;
                numbers.push(last_number(&db.state()));
            }
            Ok(numbers)
        })
        .await
        .unwrap();
    let state = fixture.agents.store.state();
    let behind = |seconds| number_at(&state, crate::time::UnixTime::from_seconds(seconds));
    assert_eq!(
        [behind(50), behind(200), behind(300)],
        [0, numbers[0], numbers[1]]
    );
}

#[tokio::test]
async fn the_waiting_launches_are_read_with_their_issues_labels() {
    let fixture = Fixture::new().await;
    crate::queue::tests::limit_globally(&fixture, 1);
    let labelled = async |name: &str| {
        let mut request = crate::queue::tests::request(&fixture, name, false).await;
        request.start.launch.issue = Some(crate::protocol::operations::LaunchIssue {
            url: "https://forge.example/team/repo/issues/1".parse().unwrap(),
            title: "Labelled".into(),
            labels: vec![format!("area/{name}")],
        });
        let admission = fixture.agents.queue_add(&*fixture.daemon, request).await;
        admission.unwrap().entry.unwrap()
    };
    let started = labelled("started").await;
    let waiting = labelled("waiting").await;
    assert_eq!(started.state, QueueState::Starting);

    let read = labelled_launches(&fixture.agents.store.state());
    let launch = LabelledLaunch {
        id: waiting.id,
        repository: waiting.repository_id.unwrap(),
        labels: vec!["area/waiting".into()],
    };
    assert_eq!(read, [launch]);
}

#[tokio::test]
async fn a_launch_queues_the_agent_of_the_workspace_it_opens_alone() {
    let fixture = Fixture::new().await;
    let other = fixture.workspace("other").await;
    let launched = crate::queue::tests::add(&fixture, "launched").await;
    let launched = launched.entry.unwrap().space().unwrap().clone();

    let state = fixture.agents.store.state();
    let queues = [launched, other.id].map(|space| queues_agent_of(&state, &space));
    assert_eq!(queues, [true, false]);
}

#[tokio::test]
async fn a_waiting_job_queues_in_its_repository_without_holding_work_there() {
    let fixture = Fixture::new().await;
    let repo = fixture.repository().await.id;
    let other = fixture.repository_named("other").await.id;
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let read = fixture.agents.store.write(move |db| {
        let space = SpaceId::from("job");
        shoal_store::test_support::seeds::bare_space(db, &space)?;
        crate::queue::jobs::queue(db, &repo, &job, &space);
        let read = |repository| {
            let state = db.state();
            (
                queues_in(&state, repository),
                queues_work_in(&state, repository),
            )
        };
        let waiting = [read(&repo), read(&other)];
        let queued = crate::queue::jobs::in_state(&db.state(), QueueState::Queued, None);
        let [entry] = &queued[..] else {
            panic!("the job is not the one waiting entry");
        };
        let moved = transition(db, &entry.id, &[EntryState::Queued], EntryState::Starting);
        assert_eq!(moved, shoal_store::transitions::Transition::Moved);
        Ok((waiting, read(&repo)))
    });
    let (waiting, admitted) = read.await.unwrap();
    assert_eq!(waiting, [(true, false), (false, false)]);
    assert_eq!(admitted, (true, true));
}

#[tokio::test]
async fn a_launch_in_a_space_removed_before_it_records_is_refused() {
    let fixture = Fixture::new().await;
    let request = crate::queue::tests::request(&fixture, "worker", false).await;
    let launch = Launch {
        id: QueueEntryId::generate(),
        repository: None,
        request: request.into(),
        state: EntryState::Queued,
        space: Some("gone".into()),
        scope: None,
        awaits: Awaits::FailedSetup,
    };
    let (records, removals) = (
        fixture.agents.records.clone(),
        fixture.agents.removals.clone(),
    );
    let recorded = (fixture.agents.store)
        .write(move |tx| {
            let refused = insert_launch(tx, &*records, &*removals, &launch);
            Ok((
                refused.map_err(|error| error.to_string()),
                queues_launch_in(&tx.state(), &"gone".into()),
            ))
        })
        .await
        .unwrap();
    let (refused, queued) = recorded;
    let reason = refused.unwrap_err();
    assert!(reason.contains("was removed"), "{reason}");
    assert!(!queued);
}

#[test]
fn each_space_starts_its_first_queued_start_or_else_has_its_failed_launch() {
    use super::seeds::{QueueEntry, queue_entry};
    use shoal_store::test_support::seeds;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [queued, failed, idle] = ["queued", "failed", "idle"].map(SpaceId::from);
    for space in [&queued, &failed, &idle] {
        seeds::bare_space(db, space).unwrap();
    }
    let entry = |id: &str, kind, state, space: &SpaceId| QueueEntry {
        space: Some(space.clone()),
        ..QueueEntry::new(id, kind, state)
    };
    seeds::bare_execution(
        db,
        "stopped",
        &queued,
        crate::state::ExecutionState::Unknown,
    )
    .unwrap();
    let restore = QueueEntry {
        execution: Some("stopped".into()),
        ..entry("restore", QueueKind::Restore, EntryState::Queued, &queued)
    };
    let launch = entry("launch", QueueKind::Launch, EntryState::Starting, &queued);
    let doomed = entry("doomed", QueueKind::Launch, EntryState::Starting, &failed);
    for entry in [&restore, &launch, &doomed] {
        queue_entry(db, entry).unwrap();
    }
    // The test reads the failed launch, not the alerts its follow-ups send.
    let (_, _follow_ups) =
        crate::queue::failures::end_start(db, &"doomed".into(), "no agent").unwrap();
    let among = Among::new([&queued, &failed, &idle]);
    let pending = pending_starts(&db.state(), &among);
    let first = PendingStart {
        kind: StartKind::Restore,
        state: QueueState::Queued,
    };
    let failure = PendingStart {
        kind: StartKind::Launch,
        state: QueueState::Failed,
    };
    assert_eq!(pending, HashMap::from([(queued, first), (failed, failure)]));
}

#[test]
fn a_launch_queued_for_a_chat_not_yet_recorded_counts_for_its_scope() {
    use super::seeds::{QueueEntry, queue_entry};
    use shoal_store::test_support::seeds;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let [scope, launching, idle] = ["scope", "launching", "idle"].map(SpaceId::from);
    for space in [&scope, &launching, &idle] {
        seeds::bare_space(db, space).unwrap();
    }
    let own = QueueEntry {
        space: Some(launching.clone()),
        ..QueueEntry::new("own", QueueKind::Launch, EntryState::Queued)
    };
    queue_entry(db, &own).unwrap();
    let chat = QueueEntry::new("chat", QueueKind::Launch, EntryState::Queued);
    queue_entry(db, &chat).unwrap();
    record::update_row(db, &chat.id, |entry| {
        entry.scope_space_id = Some(scope.clone())
    });
    let among = Among::new([&scope, &launching, &idle]);
    let queued = queued_launches(&db.state(), &among);
    assert_eq!(queued, HashSet::from([scope, launching]));
}

#[tokio::test]
async fn inserting_a_launch_settles_only_its_recorded_space() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("worker").await;
    let request = crate::queue::tests::launch_in(&workspace, false);
    let records = fixture.agents.records.clone();
    let removals = fixture.agents.removals.clone();
    fixture
        .agents
        .store
        .write(move |tx| {
            for space in [None, Some(workspace.id.clone())] {
                let launch = Launch {
                    id: QueueEntryId::generate(),
                    repository: None,
                    request: request.clone().into(),
                    state: EntryState::Queued,
                    space: space.clone(),
                    scope: None,
                    awaits: Awaits::FailedSetup,
                };
                let effects = insert_launch(tx, &*records, &*removals, &launch)?;
                assert_eq!(
                    effects,
                    space.as_ref().map(FollowUps::settle).unwrap_or_default()
                );
            }
            Ok(())
        })
        .await
        .unwrap();
    assert!(fixture.recorded.settled.lock().unwrap().is_empty());
}
