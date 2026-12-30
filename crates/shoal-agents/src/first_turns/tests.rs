use super::*;
use crate::stand_in::Fixture;
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert, Sender};

#[test]
fn an_unprompted_session_waits_at_its_empty_prompt_until_a_turn_starts() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    opened(db, &id, NewSession::Unprompted);
    assert!(at_empty_prompt(&db.state(), &id));
    // Its session start reports it idle, which starts no turn.
    follow_state(db, &id, AgentState::Idle);
    assert!(at_empty_prompt(&db.state(), &id));
    follow_state(db, &id, AgentState::Working);
    assert!(!at_empty_prompt(&db.state(), &id));
}

#[test]
fn a_prompted_session_replaces_one_that_waited_at_its_empty_prompt() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    opened(db, &id, NewSession::Unprompted);
    opened(db, &id, NewSession::Prompted);
    assert!(!at_empty_prompt(&db.state(), &id));
}

/// What the agent of a new workspace did since a restore, whose wait ended
/// when `due`, from the stop that saved `record`, with each of `sent` queued
/// to it unread.
async fn after_restore(record: &str, due: bool, sent: Vec<NewAlert>) -> SinceRestore {
    let fixture = Fixture::new().await;
    let id = fixture.workspace("work").await.id;
    let execution = ExecutionId::from("stopped");
    (fixture.agents)
        .seed_saved_json(&*fixture.daemon, &id, &execution, record)
        .await
        .unwrap();
    for alert in sent {
        (fixture.agents)
            .queue_alert(&*fixture.daemon, &id, alert, false)
            .await
            .unwrap();
    }
    let write = move |tx: &Write<'_>| {
        restoring(tx, &id, &execution, due);
        // Its session start reports it idle, which starts no turn.
        follow_state(tx, &id, AgentState::Idle);
        let since = since_restore(&tx.state(), &id);
        follow_state(tx, &id, AgentState::Working);
        assert_eq!(since_restore(&tx.state(), &id), SinceRestore::Turned);
        Ok(since)
    };
    fixture.agents.store.write(write).await.unwrap()
}

const IDLE: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped","turn":"idle"}"#;
const WORKING: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped","turn":"working"}"#;

fn passive(sender: Sender) -> NewAlert {
    let alert = NewAlert::shoal(AlertKind::Message, About::default(), "Rebase".into());
    NewAlert { sender, ..alert }.waking(false)
}

#[tokio::test]
async fn a_restore_with_something_to_start_a_turn_with_misses_it_until_the_agent_works() {
    let cases = [
        (IDLE, false, vec![passive(Sender::User)]),
        (IDLE, false, vec![passive(Sender::Space)]),
        (IDLE, false, vec![passive(Sender::Shoal).waking(true)]),
        (IDLE, true, vec![]),
        (WORKING, false, vec![]),
    ];
    for (record, due, sent) in cases {
        let shown = format!("{record}, due {due}, {} sent", sent.len());
        let since = after_restore(record, due, sent).await;
        assert_eq!(since, SinceRestore::MissedTurn, "{shown}");
    }
}

#[tokio::test]
async fn a_resume_with_nothing_to_start_a_turn_with_idles() {
    for sent in [vec![], vec![passive(Sender::Shoal)]] {
        assert_eq!(after_restore(IDLE, false, sent).await, SinceRestore::Idled);
    }
}
