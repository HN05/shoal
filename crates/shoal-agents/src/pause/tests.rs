use shoal_core::test_support::stalls::guard;
use std::sync::atomic::Ordering;

use shoal_daemon_base::jobs::JobStop;
use shoal_protocol::{
    hub::packages::{Handing, Leaving},
    space_names::SpaceSelector,
};

use super::FINISH_RETRY;
use crate::restart_recovery::{REATTACH_WINDOW, WRAPPER_POLL_INTERVAL};
use crate::{
    stand_in::Fixture,
    state::{AgentState, ExecutionState},
};
use shoal_protocol::model::Execution;
use std::time::Duration;

#[tokio::test]
async fn a_pause_holds_admission_through_a_restart_until_unpaused() {
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let (since, stop) = agents.pause().await.unwrap();
    // Until its stop ran, an unpause is refused.
    assert!(agents.unpause(daemon).await.is_err());
    agents.stop_for_pause(daemon, stop.unwrap()).await;
    assert!(agents.agent_queue.holds_admission());
    // Pausing again keeps since when it is paused, and stops what started
    // since.
    let (again, stop) = agents.pause().await.unwrap();
    assert_eq!(again, since);
    agents.stop_for_pause(daemon, stop.unwrap()).await;
    // A new daemon finds the pause in the store.
    agents.agent_queue.pause(None);
    agents.keep_pause().await.unwrap();
    assert_eq!(agents.paused_since(), Some(since));
    assert!(agents.agent_queue.holds_admission());
    assert_eq!(agents.unpause(daemon).await.unwrap(), Some(since));
    assert!(!agents.agent_queue.holds_admission());
    assert_eq!(fixture.recorded.stays.load(Ordering::SeqCst), 1);
    // Unpausing a machine that is not paused retires nothing.
    assert_eq!(agents.unpause(daemon).await.unwrap(), None);
    assert_eq!(fixture.recorded.stays.load(Ordering::SeqCst), 1);
    agents.keep_pause().await.unwrap();
    assert!(!agents.agent_queue.holds_admission());
}

#[tokio::test]
async fn a_pause_hands_over_the_spaces_with_work_and_ends_ci_jobs() {
    let fixture = Fixture::new().await;
    let (working, idle) = (
        fixture.workspace("working").await,
        fixture.workspace("idle").await,
    );
    for (workspace, state) in [(&working, AgentState::Working), (&idle, AgentState::Idle)] {
        let space = SpaceSelector::id(&workspace.id);
        (fixture.agents)
            .set_agent_state(&*fixture.daemon, &space, state, None, None)
            .await
            .unwrap();
    }
    let (_, stop) = fixture.agents.pause().await.unwrap();
    (fixture.agents)
        .stop_for_pause(&*fixture.daemon, stop.unwrap())
        .await;
    assert_eq!(
        *fixture.recorded.handings.lock().unwrap(),
        [Handing([working.id].into())]
    );
    assert_eq!(
        *fixture.recorded.leavings.lock().unwrap(),
        [Leaving::Paused]
    );
    let pause = JobStop::Pause.to_string();
    assert_eq!(*fixture.recorded.job_stops.lock().unwrap(), [pause]);
}

/// A restore the queue admitted before the pause held it, whose agent
/// registered as the pause read its spaces, goes with the others.
#[tokio::test]
async fn a_pause_hands_over_a_space_whose_restore_registers_during_the_selection() {
    let fixture = Fixture::new().await;
    let restored = fixture.workspace("restored").await;
    fixture.agent_registers(&restored.id, "restored").await;
    let (_, stop) = fixture.agents.pause().await.unwrap();
    (fixture.agents)
        .stop_for_pause(&*fixture.daemon, stop.unwrap())
        .await;
    assert_eq!(
        *fixture.recorded.handings.lock().unwrap(),
        [Handing([restored.id].into())]
    );
}

/// A daemon that ended before the pause's stop finished leaves the stop
/// unfinished: the next one refuses an unpause and runs the stop again, its
/// hand-over included, which then lets the unpause through.
#[tokio::test]
async fn a_pause_stop_a_restart_interrupted_runs_again() {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let fixture = Fixture::new().await;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    let working = fixture.workspace("working").await;
    let space = SpaceSelector::id(&working.id);
    (agents.set_agent_state(daemon, &space, AgentState::Working, None, None))
        .await
        .unwrap();
    assert!(agents.unfinished_pause_stop().await.unwrap().is_none());
    let (_, stop) = agents.pause().await.unwrap();
    // The daemon ends before the stop runs, and its claim goes with it.
    drop(stop.unwrap());
    let released = agents.claims.take(Wanted::sole(ClaimKind::PauseStop));
    released.await.unwrap().release().await.unwrap();

    assert!(agents.unpause(daemon).await.is_err());
    let stop = agents.unfinished_pause_stop().await.unwrap();
    // While it runs, no other daemon task runs it too.
    assert!(agents.unfinished_pause_stop().await.unwrap().is_none());
    agents.stop_for_pause(daemon, stop.unwrap()).await;

    assert_eq!(
        *fixture.recorded.handings.lock().unwrap(),
        [Handing([working.id].into())]
    );
    assert!(agents.unfinished_pause_stop().await.unwrap().is_none());
    assert!(agents.unpause(daemon).await.unwrap().is_some());
}

/// A pause whose stop the previous daemon left unfinished, with the unknown
/// execution of a wrapper, a running `sleep`, that outlived that daemon.
async fn stop_left_to_a_surviving_wrapper(fixture: &Fixture) -> (tokio::process::Child, Execution) {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let workspace = fixture.workspace("surviving").await;
    let wrapper = (tokio::process::Command::new("sleep").arg("600"))
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let identity = crate::process::identity::capture(wrapper.id().unwrap()).unwrap();
    let unknown = || {
        let mut execution =
            shoal_protocol::test_support::execution("surviving", workspace.id.as_str());
        (execution.state, execution.wrapper) = (ExecutionState::Unknown, identity.clone());
        execution
    };
    let (recorded, execution) = (unknown(), unknown());
    let seeded = (fixture.agents.store)
        .write(move |db| shoal_store::test_support::seeds::execution(db, &recorded));
    seeded.await.unwrap();
    let (_, stop) = fixture.agents.pause().await.unwrap();
    drop(stop.unwrap());
    let released = (fixture.agents.claims).take(Wanted::sole(ClaimKind::PauseStop));
    released.await.unwrap().release().await.unwrap();
    (wrapper, execution)
}

/// The stop an earlier daemon left unfinished, rerun once the surviving
/// wrapper reattached or exited, which `ends` makes it do `after` the rerun
/// began waiting. How long the rerun waited.
async fn rerun_stop_waits(
    ends: impl AsyncFnOnce(&Fixture, &mut tokio::process::Child, Execution),
    after: Duration,
) -> Duration {
    let fixture = std::sync::Arc::new(Fixture::new().await);
    let (mut wrapper, execution) = stop_left_to_a_surviving_wrapper(&fixture).await;
    let started = tokio::time::Instant::now();
    let rerun = tokio::spawn({
        let fixture = fixture.clone();
        async move { fixture.agents.unfinished_pause_stop().await }
    });
    // The rerun looks for surviving wrappers before it first sleeps.
    tokio::task::yield_now().await;
    tokio::time::sleep(after).await;
    assert!(
        !rerun.is_finished(),
        "the stop ran before the wrapper ended"
    );
    ends(&fixture, &mut wrapper, execution).await;
    assert!(rerun.await.unwrap().unwrap().is_some());
    started.elapsed()
}

#[tokio::test]
async fn a_rerun_pause_stop_waits_for_a_surviving_wrapper_to_reattach() {
    let reattaches =
        async |fixture: &Fixture, _: &mut tokio::process::Child, mut execution: Execution| {
            // A pause meanwhile leaves the stop to the rerun, which waits.
            assert!(fixture.agents.pause().await.unwrap().1.is_none());
            execution.state = ExecutionState::Running;
            let reattached = (fixture.agents.store)
                .write(move |db| shoal_store::test_support::seeds::execution(db, &execution));
            reattached.await.unwrap();
        };
    let after = 2 * WRAPPER_POLL_INTERVAL;
    assert!(rerun_stop_waits(reattaches, after).await < REATTACH_WINDOW);
}

#[tokio::test]
async fn a_rerun_pause_stop_waits_for_a_surviving_wrapper_to_exit() {
    let exits = async |_: &Fixture, wrapper: &mut tokio::process::Child, _| {
        wrapper.kill().await.unwrap();
    };
    let after = 2 * WRAPPER_POLL_INTERVAL;
    assert!(rerun_stop_waits(exits, after).await < REATTACH_WINDOW);
}

#[tokio::test(start_paused = true)]
async fn a_rerun_pause_stop_waits_at_most_its_window_for_surviving_wrappers() {
    let after = REATTACH_WINDOW - Duration::from_secs(1);
    let stays = async |_: &Fixture, _: &mut tokio::process::Child, _| {};
    let waited = rerun_stop_waits(stays, after).await;
    assert!(waited >= REATTACH_WINDOW, "{waited:?}");
}

#[tokio::test]
async fn an_unpause_is_refused_until_the_pause_s_hand_over_ends() {
    let fixture = std::sync::Arc::new(Fixture::new().await);
    let sending = fixture.recorded.handing_gate.write().await;
    let (_, stop) = fixture.agents.pause().await.unwrap();
    let stopping = tokio::spawn({
        let fixture = fixture.clone();
        async move {
            let stop = stop.unwrap();
            fixture.agents.stop_for_pause(&*fixture.daemon, stop).await
        }
    });
    guard(
        "the hand-over's start",
        fixture.recorded.handing_started.notified(),
    )
    .await;
    assert!(fixture.agents.unpause(&*fixture.daemon).await.is_err());
    // A pause meanwhile leaves the stop to the one under way.
    assert!(fixture.agents.pause().await.unwrap().1.is_none());
    assert!(fixture.agents.agent_queue.holds_admission());
    drop(sending);
    stopping.await.unwrap();
    assert!(
        fixture
            .agents
            .unpause(&*fixture.daemon)
            .await
            .unwrap()
            .is_some()
    );
}

/// The stop holds an unpause off until the store records it finished.
#[tokio::test]
async fn a_pause_stop_the_store_refuses_to_record_finished_records_it_once_it_can() {
    use shoal_store::test_support::set_writer_read_only;
    let fixture = std::sync::Arc::new(Fixture::new().await);
    let sending = fixture.recorded.handing_gate.write().await;
    let (_, stop) = fixture.agents.pause().await.unwrap();
    let stopping = tokio::spawn({
        let fixture = fixture.clone();
        async move {
            let stop = stop.unwrap();
            fixture.agents.stop_for_pause(&*fixture.daemon, stop).await
        }
    });
    guard(
        "the hand-over's start",
        fixture.recorded.handing_started.notified(),
    )
    .await;
    set_writer_read_only(&fixture.agents.store, true).await;
    drop(sending);
    tokio::time::sleep(2 * FINISH_RETRY).await;
    assert!(!stopping.is_finished(), "the stop ended unrecorded");
    set_writer_read_only(&fixture.agents.store, false).await;
    stopping.await.unwrap();
    assert!(
        fixture
            .agents
            .unpause(&*fixture.daemon)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_pause_waits_for_an_unpause_under_way_and_still_stops_the_work() {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let fixture = Fixture::new().await;
    let agents = &fixture.agents;
    // As an unpause holds it from clearing the pause until admission
    // resumes.
    let unpausing = (agents.claims.take(Wanted::sole(ClaimKind::PauseChange)))
        .await
        .unwrap();

    let pausing = agents.pause();
    tokio::pin!(pausing);
    tokio::select! {
        _ = &mut pausing => panic!("paused while an unpause was under way"),
        () = agents.claims.refused.notified() => {}
    }
    assert_eq!(agents.paused_since(), None);
    unpausing.release().await.unwrap();
    let (_, stop) = pausing.await.unwrap();

    assert!(stop.is_some(), "the pause runs its own stop");
    assert!(agents.agent_queue.holds_admission());
}
