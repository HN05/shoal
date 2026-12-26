use std::collections::BTreeMap;

use anyhow::bail;
use shoal_protocol::space_names::SpaceSelector;

use super::*;
use crate::execution::recovery::LastSession;
use crate::stand_in::Fixture;

const STOPPED: &str = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;

fn last_session(execution: &str) -> LastSession {
    LastSession {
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
        converted: false,
        handoff: None,
    }
}

/// A workspace with a last session, a stopped agent that asked the queue
/// for its restore and a stopped agent whose restore waits in the queue.
async fn finishing() -> (Fixture, SpaceId) {
    let fixture = Fixture::new().await;
    let id = fixture.workspace("finished").await.id;
    let daemon = &*fixture.daemon;
    let agents = &fixture.agents;
    for execution in ["requested", "queued"] {
        let execution = ExecutionId::from(execution);
        agents
            .seed_saved_json(daemon, &id, &execution, STOPPED)
            .await
            .unwrap();
    }
    let environment = BTreeMap::from([("A".to_owned(), "1".to_owned())]);
    (agents.seed_restore_request(daemon, &"requested".into(), environment))
        .await
        .unwrap();
    (agents.queue_stopped_restore(
        daemon,
        &SpaceSelector::id(&id),
        &"queued".into(),
        BTreeMap::new(),
    ))
    .await
    .unwrap();
    (agents.save_last_session(daemon, &id, last_session("last")))
        .await
        .unwrap();
    (fixture, id)
}

async fn cause(fixture: &Fixture, execution: &str) -> Option<EndCause> {
    let record = fixture.agents.saved_record(&execution.into()).await;
    record.and_then(|record| record.cause)
}

#[tokio::test]
async fn finished_work_leaves_its_stopped_agents_to_a_resume_in_one_write() {
    let (fixture, id) = finishing().await;

    let finished = id.clone();
    let failures = fixture.agents.restarts.failures.clone();
    let follow_ups = (fixture.agents.store)
        .write(move |tx| finish_work(tx, &finished, &failures))
        .await
        .unwrap();

    let agents = &fixture.agents;
    assert!(agents.saved_last_session(&"last".into()).await.is_none());
    assert!(agents.restores_underway(&id).is_empty());
    for execution in ["requested", "queued"] {
        assert_eq!(
            cause(&fixture, execution).await,
            Some(EndCause::WorkDone),
            "{execution}"
        );
    }
    let woken = FollowUps::wake(shoal_daemon_base::signals::Wake::Agents);
    assert_eq!(follow_ups, woken.and(FollowUps::settle(&id)));
}

#[tokio::test]
async fn a_failed_write_keeps_the_restores_and_sessions() {
    let (fixture, id) = finishing().await;

    let finished = id.clone();
    let failures = fixture.agents.restarts.failures.clone();
    let failed: anyhow::Result<()> = (fixture.agents.store)
        .write(move |tx| {
            drop(finish_work(tx, &finished, &failures)?);
            bail!("a later write failed")
        })
        .await;

    assert!(failed.is_err());
    let agents = &fixture.agents;
    assert!(agents.saved_last_session(&"last".into()).await.is_some());
    let underway = agents.restores_underway(&id);
    assert_eq!(underway.len(), 2, "{underway:?}");
    assert_eq!(cause(&fixture, "queued").await, None);
}
