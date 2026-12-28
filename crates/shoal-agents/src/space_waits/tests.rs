use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sleep::WakeTimer;

use crate::stand_in::Fixture;
use crate::time::UnixTime;

/// A fixture with a workspace `busy`, whose ID it returns.
async fn space() -> (Fixture, SpaceId) {
    let fixture = Fixture::new().await;
    let id = fixture.workspace("busy").await.id;
    (fixture, id)
}

async fn waits(fixture: &Fixture, id: &SpaceId) -> bool {
    fixture
        .agents
        .space_waits(&*fixture.daemon, id)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_space_with_nothing_to_wait_on_does_not_wait() {
    let (fixture, id) = space().await;
    assert!(!waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_its_timer() {
    let (fixture, id) = space().await;
    let (space, timer) = (
        id.clone(),
        WakeTimer {
            at: UnixTime::now(),
            message: None,
        },
    );
    let _timer_set = (fixture.agents.store)
        .write(move |tx| Ok(crate::wake_timers::set(tx, &space, &timer)))
        .await
        .unwrap();
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_a_run_that_outlived_its_agents_stop() {
    let (fixture, id) = space().await;
    let space = id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            crate::handed_runs::tests::record_kept_run(tx, &space);
            Ok(())
        })
        .await
        .unwrap();
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_the_activity_of_what_it_watches() {
    let (fixture, id) = space().await;
    fixture.recorded.open_prs.lock().unwrap().insert(id.clone());
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_the_holder_of_its_thread() {
    let (fixture, id) = space().await;
    (fixture.recorded.waiting_threads.lock().unwrap()).insert(id.clone());
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_the_decision_of_its_request() {
    let (fixture, id) = space().await;
    (fixture.recorded.pending_requests.lock().unwrap()).insert(id.clone());
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_a_space_below_it_with_an_agent() {
    let (fixture, id) = space().await;
    let quiet = fixture.stopped_chat("quiet", "chat", None).await;
    fixture.place_below(&quiet, &id).await;
    assert!(!waits(&fixture, &id).await);
    let child = fixture.chat("child").await;
    fixture.place_below(&child, &id).await;
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_below_whose_agent_exited_is_nothing_to_wait_on() {
    let (fixture, id) = space().await;
    let exited = fixture.workspace("exited").await.id;
    fixture.place_below(&exited, &id).await;
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    let execution = shoal_ids::execution_ids::ExecutionId::from("exited-agent");
    (fixture
        .agents
        .seed_exited(&*fixture.daemon, &exited, &execution, &agent))
    .await
    .unwrap();
    assert!(fixture.agents.own_agents().await.unwrap().has(&exited));
    assert!(!waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_a_space_below_whose_untracked_agent_reports() {
    let (fixture, id) = space().await;
    let child = fixture.workspace("untracked").await.id;
    fixture.place_below(&child, &id).await;
    let reporting = child.clone();
    (fixture.agents.store)
        .write(move |tx| {
            crate::turn_state::store::put(
                tx,
                &reporting,
                &crate::turn_state::store::Recorded {
                    state: crate::state::AgentState::Working,
                    execution: None,
                    since: crate::time::UnixTime::from_seconds(1),
                    prompt_cache_expires_at: None,
                    interrupted: false,
                    failed_wake: None,
                },
            );
            Ok(())
        })
        .await
        .unwrap();
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_what_reports_to_it_through_another_machine() {
    let (fixture, id) = space().await;
    (fixture.recorded.awaiting_elsewhere.lock().unwrap()).insert(id.clone());
    assert!(waits(&fixture, &id).await);
}

#[tokio::test]
async fn a_space_waits_for_a_space_here_below_it_through_another_machine() {
    let (fixture, id) = space().await;
    let grandchild = fixture.chat("grandchild").await;
    // Its parent runs on another machine, below `id` there.
    (fixture.recorded.reached_elsewhere.lock().unwrap()).insert(id.clone(), vec![grandchild]);
    assert!(waits(&fixture, &id).await);
}
