use shoal_daemon_base::alerts::AlertKind;
use shoal_protocol::state::AgentState;
use shoal_store::test_support::{seeds, watches::wait};

use super::admission;
use crate::queue::tests::{add, dispatch, limit_globally, stopped_agents};
use crate::stand_in::Fixture;

#[tokio::test]
async fn a_turn_state_alone_leaves_admission_asleep() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("working").await;
    let mut watch = admission(&fixture.agents);
    let waiting = wait(&mut watch);

    let id = workspace.id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            seeds::agent_state(tx, &id, AgentState::Working);
            Ok(())
        })
        .await
        .unwrap();

    assert_eq!(waiting.wakes(), 0);
}

#[tokio::test]
async fn an_alert_wakes_admission_only_where_a_restore_waits() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 2);
    let stopped = fixture.workspace("stopped").await;
    let busy = fixture.workspace("busy").await;
    let _agents = stopped_agents(&fixture, &[&stopped]).await;
    let mut watch = admission(&fixture.agents);
    let tell = |id| {
        let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
        async move {
            let text = "Look at the failed check".to_owned();
            (agents.queue_agent_message(daemon, id, AlertKind::Message, text))
                .await
                .unwrap();
        }
    };

    tell(&busy.id).await;
    assert_eq!(watch.drain(), None);
    tell(&stopped.id).await;
    assert!(watch.drain().is_some());
}

#[tokio::test]
async fn admission_goes_idle_after_the_pass_its_own_writes_wake() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    let first = add(&fixture, "first").await.entry.unwrap();
    let second = add(&fixture, "second").await.entry.unwrap();
    let mut watch = admission(&fixture.agents);

    (fixture.agents)
        .fail_queue_entry(&*fixture.daemon, &first.id, "setup failed")
        .await
        .unwrap();
    let mut passes = 0;
    while watch.drain().is_some() {
        dispatch(&fixture).await;
        passes += 1;
        assert!(passes <= 3, "admission kept waking itself");
    }

    assert!(crate::queue::tests::started(&second.id));
    assert_eq!(passes, 2);
}

#[tokio::test]
async fn a_pass_that_admits_nothing_leaves_admission_asleep() {
    let fixture = Fixture::new().await;
    limit_globally(&fixture, 1);
    add(&fixture, "first").await;
    add(&fixture, "second").await;
    let mut watch = admission(&fixture.agents);

    dispatch(&fixture).await;

    assert_eq!(watch.drain(), None);
}
