//! A command that names caches, from its request to its start.
use std::time::Duration;

use shoal_schedule::warmth::Demand;
use tokio::time::{Instant, timeout};

use super::*;
use crate::{model::HeldBy, queue::cache_needs::CacheNeeds};

async fn naming_fixture() -> Fixture {
    let config = "[commands]\ntest = { cmd = [\"cargo\", \"test\"], caches = [\"target\"] }\n\
        [caches.target]\nwarm = [\"true\"]\n\
        [machine.overload.disk]\nenabled = false";
    Fixture::with_config(config).await
}

#[tokio::test]
async fn a_command_takes_warmed_outputs_before_it_learns_it_may_start() {
    let fixture = naming_fixture().await;
    let workspace = fixture.workspace("api").await;
    let took = &fixture.recorded.took_warmed;
    fixture.recorded.holds_takes.send_replace(true);
    let mut wrapper = admit(&fixture, &workspace, false).await;

    let expected = [(workspace.id.clone(), vec!["target".to_owned()])];
    (took.subscribe().wait_for(|took| *took == expected))
        .await
        .unwrap();
    // The clock moves on only once the runtime idles, after a frame sent already.
    tokio::time::pause();
    let early = timeout(Duration::from_millis(10), wrapper.frame()).await;
    tokio::time::resume();
    assert!(early.is_err(), "{early:?}");
    fixture.recorded.holds_takes.send_replace(false);
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
}

#[tokio::test]
async fn a_command_that_runs_already_takes_no_outputs() {
    let fixture = naming_fixture().await;
    let workspace = fixture.workspace("api").await;
    command_execution(&fixture, &workspace, "own", std::process::id()).await;
    let running = AdmitAs::Running {
        execution: "own".into(),
        jobs_at_start: None,
        so_far: None,
        first_run: None,
    };
    let (response, mut wrapper) =
        request(&fixture, &workspace, test_command(), false, running).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    assert!(fixture.recorded.took_warmed.borrow().is_empty());
}

#[tokio::test]
async fn the_dispatcher_wakes_when_a_command_s_patience_ends() {
    let fixture = naming_fixture().await;
    let workspace = fixture.workspace("api").await;
    let needs = CacheNeeds::Command {
        demands: vec![Demand {
            cache: "target".into(),
            limit: Some(Duration::from_secs(600)),
        }],
        revision: None,
    };
    let needed = &fixture.recorded.command_needs;
    needed.lock().unwrap().insert(workspace.id.clone(), needs);
    let mut wrapper = admit(&fixture, &workspace, false).await;
    tokio::time::pause();
    let AdmissionFrame::Waiting { held, .. } = wrapper.frame().await else {
        panic!("the command did not wait for the warming");
    };
    let Some(HeldBy::Warming { caches, until }) = held else {
        panic!("{held:?}");
    };
    assert_eq!(caches, ["target"]);
    assert!(until.is_some());

    let waiting = Instant::now();
    let patience_ends = async {
        while waiting.elapsed() < Duration::from_secs(500) {
            fixture.agents.agent_queue.woken().await;
        }
    };
    let woke = timeout(Duration::from_secs(700), patience_ends).await;
    assert!(woke.is_ok(), "nothing woke it");
}
