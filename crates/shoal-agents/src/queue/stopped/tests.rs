use super::*;
use crate::execution::recovery::LastSession;
use crate::stand_in::Fixture;
use crate::stand_in::completions::Reopened;
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_store::test_support::seeds;

/// Queue the restore of `execution` in the fixture's space, `starting`
/// or waiting, its last session kept by a conversion when `converted`.
async fn queue_restore(fixture: &Fixture, execution: &str, starting: bool, converted: bool) {
    let last = LastSession {
        narrowing: Default::default(),
        mode: "worker".into(),
        model: Default::default(),
        execution: execution.into(),
        agent: "claude".into(),
        session: Some("s1".into()),
        moved: false,
        copied: None,
        origin: None,
        stop: None,
        turn: None,
        converted,
        handoff: None,
    };
    (fixture
        .agents
        .save_last_session(&*fixture.daemon, &SpaceId::from("workspace"), last))
    .await
    .unwrap();
    let state = if starting {
        EntryState::Starting
    } else {
        EntryState::Queued
    };
    let execution = execution.to_owned();
    (fixture.agents.store)
        .write(move |db| {
            let restore = crate::queue::store::seeds::QueueEntry {
                repository: Some("repo".into()),
                space: Some("workspace".into()),
                execution: Some(execution.as_str().into()),
                ..crate::queue::store::seeds::QueueEntry::new(
                    &execution,
                    QueueKind::Restore,
                    state,
                )
            };
            let entry =
                serde_json::json!({"name": "work", "agent": "claude", "created_at": 0, "seen_at": 0});
            let record = serde_json::json!({"kind": "restore", "entry": entry, "env": {}});
            crate::queue::store::seeds::queue_entry_with(db, &restore, record)?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_conversions_or_a_starting_restore_moves_the_agent() {
    let fixture = Fixture::new().await;
    (fixture.agents.store)
        .write(|db| {
            seeds::ready_workspace(db, "repo", "workspace", "work")?;
            Ok(())
        })
        .await
        .unwrap();
    let space = SpaceId::from("workspace");
    let moves = || fixture.agents.restores_moved_agent(&space);

    // A restore protection queued waits its turn.
    queue_restore(&fixture, "protected", false, false).await;
    assert!(!moves().await.unwrap());

    queue_restore(&fixture, "converted", false, true).await;
    assert!(moves().await.unwrap());

    (fixture.agents.store)
        .write(|db| Ok(crate::queue::store::record::remove(db, &"converted".into())))
        .await
        .unwrap();
    queue_restore(&fixture, "starting", true, false).await;
    assert!(moves().await.unwrap());
}

#[test]
fn a_failed_restores_alert_names_the_wrappers_error() {
    let agent = "claude".into();
    let message = failed_restore_message(&agent, 1, Some("launch workspace command: denied"));
    assert!(
        message.contains("exit code 1: launch workspace command: denied;"),
        "{message}"
    );
    let message = failed_restore_message(&agent, 1, None);
    assert!(message.contains("exit code 1;"), "{message}");
}

#[tokio::test]
async fn new_and_kept_restores_reopen_before_settling() {
    let fixture = Fixture::new().await;
    let space: Space = fixture.workspace("restore").await.into();
    let execution = ExecutionId::from("stopped");
    let daemon = &*fixture.daemon;
    fixture
        .agents
        .seed_saved_json(
            daemon,
            &space.id,
            &execution,
            r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#,
        )
        .await
        .unwrap();
    let asked = (StoppedStart::Queued, Asker::Resume);
    let reopened = ForeignFollowUps::new(Reopened(space.id.clone()));
    let expected = FollowUps::call(Call::Reopened(reopened)).and(FollowUps::settle(&space.id));
    for _ in 0..2 {
        let (_, effects) = fixture
            .agents
            .record_stopped_restore(daemon, &space, &execution, BTreeMap::new(), asked)
            .await
            .unwrap()
            .expect("a resume's restore is recorded");
        assert_eq!(effects, expected);
    }
}

/// An immediate start that manual sleep refuses fails after the restore
/// and its withdrawal commit, and still runs the withdrawal's follow-ups.
#[tokio::test]
async fn a_refused_immediate_start_still_follows_up_its_withdrawal() {
    let fixture = Fixture::new().await;
    let space: Space = fixture.workspace("held").await.into();
    let selector = SpaceSelector::id(&space.id);
    let execution = ExecutionId::from("stopped");
    let daemon = &*fixture.daemon;
    let record = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;
    (fixture
        .agents
        .seed_saved_json(daemon, &space.id, &execution, record))
    .await
    .unwrap();
    let manual = Some(crate::state::Sleep::Manual);
    (fixture.agents.sleep(daemon, &selector, manual, None))
        .await
        .unwrap();

    let started = fixture
        .agents
        .start_stopped_restore(daemon, &selector, &execution, BTreeMap::new())
        .await;

    let error = format!("{:#}", started.unwrap_err());
    assert!(error.contains("manual sleep"), "{error}");
    let reopened = fixture.recorded.reopened.lock().unwrap().clone();
    let spaces: Vec<_> = reopened.into_iter().map(|(id, _)| id).collect();
    assert_eq!(spaces, [space.id]);
}
