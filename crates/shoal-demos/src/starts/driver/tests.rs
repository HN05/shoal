use std::sync::Arc;
use std::time::Duration;

use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::Unplaced;
use shoal_store::test_support::refusals::{self, Refusal};
use shoal_store::test_support::watches;

use super::*;
use crate::stand_in::Fixture;
use crate::starts::decide::{Effect, KEPT, LIMIT};
use crate::starts::records::{Placed, Start, State};

fn start(workspace: &SpaceId, launch: &str, name: &str, state: State, at: UnixTime) -> Start {
    Start {
        launch: launch.into(),
        workspace: workspace.clone(),
        name: name.into(),
        state,
        changed_at: at,
        placed: Placed {
            demo: Unplaced {
                id: launch.into(),
                name: name.into(),
                preset: None,
                open: None,
                scheme: None,
                viewer_command: None,
                environment: Default::default(),
            },
            command: vec!["serve".into()],
            env: Default::default(),
            tells: None,
        },
        place: None,
    }
}

async fn begin(fixture: &Fixture, start: Start) {
    let begun = (fixture.demos.store).write(move |tx| {
        let follow_ups = records::begin(tx, &start, Effect::Place)?;
        Ok(!follow_ups.is_empty())
    });
    assert!(begun.await.unwrap());
}

async fn ran(fixture: &Fixture, workspace: &SpaceId, launch: &str, name: &str) -> ExecutionId {
    let mut demo = crate::test_support::launch(None);
    demo.id = launch.into();
    demo.name = name.into();
    let execution = fixture.demo(workspace, demo).await.execution_id;
    let run = execution.clone();
    (fixture.demos.store)
        .write(move |tx| crate::records::mark_run(tx, &run))
        .await
        .unwrap();
    execution
}

fn state(fixture: &Fixture, launch: &str) -> Option<State> {
    records::find(&fixture.demos.store.state(), launch).map(|start| start.state)
}

fn driving(fixture: &Fixture) {
    let (demos, daemon) = (fixture.demos.clone(), Arc::clone(&fixture.daemon));
    tokio::spawn(async move { demos.run_starts(&*daemon).await });
}

async fn until_start(fixture: &Fixture, launch: &str, done: impl Fn(Option<State>) -> bool) {
    let mut changes = fixture
        .demos
        .store
        .watch_records([records::interest(launch)]);
    while !done(state(fixture, launch)) {
        changes.changed().await;
    }
}

/// The driver of a fixture whose start clock moves only as Tokio's paused
/// clock does.
async fn paused() -> Fixture {
    let fixture = Fixture::new().await;
    fixture.demos.start_clock.pause();
    driving(&fixture);
    fixture
}

fn work(launches: &[&str]) -> Work {
    let mut work = Work::default();
    work.add_launches(launches.iter().map(|launch| (*launch).to_owned()));
    work
}

#[tokio::test(start_paused = true)]
async fn a_waiting_start_times_out_at_its_deadline_without_another_commit() {
    let fixture = paused().await;
    let workspace = fixture.workspace("first").await;
    let began = fixture.demos.start_clock.now();
    begin(
        &fixture,
        start(&workspace.id, "late", "site", State::Placing, began),
    )
    .await;
    until_start(&fixture, "late", |state| state != Some(State::Placing)).await;
    let Some(State::Failed(error)) = state(&fixture, "late") else {
        panic!("the start did not fail: {:?}", state(&fixture, "late"));
    };
    assert!(error.contains("did not start"), "{error}");
    let failed_at = fixture.demos.start_clock.now();
    assert!(failed_at >= began + LIMIT, "{failed_at:?}");
}

#[tokio::test(start_paused = true)]
async fn a_start_that_ran_goes_once_kept_long_enough_without_another_commit() {
    let fixture = paused().await;
    let workspace = fixture.workspace("first").await;
    let ended = fixture.demos.start_clock.now();
    begin(
        &fixture,
        start(&workspace.id, "ran", "site", State::Running, ended),
    )
    .await;
    until_start(&fixture, "ran", |state| state.is_none()).await;
    let forgotten_at = fixture.demos.start_clock.now();
    assert!(forgotten_at >= ended + KEPT, "{forgotten_at:?}");
}

#[tokio::test]
async fn a_pass_checks_only_the_starts_its_changes_name() {
    let fixture = Fixture::new().await;
    let first = fixture.workspace("first").await;
    let second = fixture.workspace("second").await;
    let expired = UnixTime::now() - LIMIT - Duration::from_secs(1);
    begin(
        &fixture,
        start(&first.id, "late", "site", State::Placing, expired),
    )
    .await;
    begin(
        &fixture,
        start(&first.id, "tui", "tui", State::Placing, expired),
    )
    .await;
    begin(
        &fixture,
        start(&second.id, "site", "site", State::Placing, expired),
    )
    .await;
    let pass = fixture
        .demos
        .drive_starts(&*fixture.daemon, &work(&["late"]))
        .await
        .unwrap();
    assert_eq!(pass.checked, [("late".to_owned(), None)]);
    assert!(matches!(state(&fixture, "late"), Some(State::Failed(_))));
    assert_eq!(state(&fixture, "tui"), Some(State::Placing));
    assert_eq!(state(&fixture, "site"), Some(State::Placing));
}

#[tokio::test]
async fn a_time_out_the_store_refuses_is_checked_again() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let expired = UnixTime::now() - LIMIT - Duration::from_secs(1);
    begin(
        &fixture,
        start(&workspace.id, "late", "site", State::Placing, expired),
    )
    .await;
    let full = Refusal::of(&["demo_starts"], "database or disk is full");
    full.impose_in(&fixture.demos.store).await.unwrap();
    let late = work(&["late"]);
    let pass = fixture.demos.drive_starts(&*fixture.daemon, &late).await;
    assert_eq!(pass.unwrap().refused, ["late"]);
    assert_eq!(state(&fixture, "late"), Some(State::Placing));
    refusals::lift_in(&fixture.demos.store).await.unwrap();
    let pass = fixture.demos.drive_starts(&*fixture.daemon, &late).await;
    assert!(pass.unwrap().refused.is_empty());
    assert!(matches!(state(&fixture, "late"), Some(State::Failed(_))));
}

#[tokio::test]
async fn a_change_during_a_pass_reaches_the_next_check() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let now = UnixTime::now();
    begin(
        &fixture,
        start(&workspace.id, "ours", "site", State::Placing, now),
    )
    .await;
    ran(&fixture, &workspace.id, "ours", "site").await;
    let mut changes = fixture
        .demos
        .store
        .watch_records(records::driver_interests());
    let every = Work::every_start();
    let pass = fixture.demos.drive_starts(&*fixture.daemon, &every).await;
    assert_eq!(pass.unwrap().checked, [("ours".to_owned(), None)]);
    let mut next = Work::default();
    next.add_changes(changes.drain());
    assert_eq!(next, work(&["ours"]));
    let pass = fixture.demos.drive_starts(&*fixture.daemon, &next).await;
    let Some(Start { changed_at, .. }) = records::find(&fixture.demos.store.state(), "ours") else {
        panic!("the start went");
    };
    assert_eq!(
        pass.unwrap().checked,
        [("ours".to_owned(), Some(changed_at + KEPT))]
    );
}

#[tokio::test]
async fn only_a_kept_start_or_its_demo_wakes_the_driver() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let mut driver = fixture
        .demos
        .store
        .watch_records(records::driver_interests());
    let waiting = watches::wait(&mut driver);
    let other = fixture.workspace("second").await;
    ran(&fixture, &other.id, "unstarted", "site").await;
    assert_eq!(waiting.wakes(), 0);
    drop(waiting);
    let now = UnixTime::now();
    begin(
        &fixture,
        start(&workspace.id, "ours", "site", State::Placing, now),
    )
    .await;
    driver.drain();
    let waiting = watches::wait(&mut driver);
    ran(&fixture, &workspace.id, "ours", "site").await;
    assert_ne!(waiting.wakes(), 0);
    drop(waiting);
    let mut work = Work::default();
    work.add_changes(driver.drain());
    assert_eq!(work, self::work(&["ours"]));
}
