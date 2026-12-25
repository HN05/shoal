use shoal_selectors::Selector;
use std::collections::BTreeMap;
use std::sync::Arc;

use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::demos::{Demo, Launch, PORT, Preset};
use shoal_protocol::model::Workspace;
use shoal_store::test_support::{seeds, watches};
use tokio::task::JoinHandle;

use super::*;
use crate::stand_in::Fixture;

fn web(cmd: &[&str]) -> Demo {
    Demo {
        cmd: cmd.iter().map(|arg| (*arg).to_owned()).collect(),
        preset: Some(Preset::Web),
        open: None,
        scheme: None,
        viewer: None,
        ports: None,
    }
}

fn start(launch: &str) -> Asked {
    Asked {
        name: None,
        command: Vec::new(),
        overrides: Default::default(),
        queue: false,
        launch: launch.into(),
        env: None,
    }
}

async fn configured() -> (Fixture, Workspace) {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    fixture.configure("site", web(&["npm", "run", "dev"]));
    let (demos, daemon) = (fixture.demos.clone(), Arc::clone(&fixture.daemon));
    tokio::spawn(async move { demos.run_starts(&*daemon).await });
    (fixture, workspace)
}

fn root() -> Caller {
    Caller::root().clone()
}

type Answer = JoinHandle<Result<Allocation<Box<Running>>>>;

fn spawn(fixture: &Fixture, workspace: &Workspace, caller: Caller, start: Asked) -> Answer {
    let (connected, client) = tokio::sync::watch::channel(());
    spawn_for(fixture, workspace, caller, start, client, connected)
}

fn spawn_for<T: Send + 'static>(
    fixture: &Fixture,
    workspace: &Workspace,
    caller: Caller,
    start: Asked,
    client: Client,
    connected: T,
) -> Answer {
    let (demos, daemon) = (fixture.demos.clone(), Arc::clone(&fixture.daemon));
    let selector = SpaceSelector::id(&workspace.id);
    tokio::spawn(async move {
        let _connected = connected;
        (demos.start(&*daemon, &caller, &selector, start, client)).await
    })
}

async fn placed(fixture: &Fixture, answer: &mut Answer) -> Placement {
    tokio::select! {
        mut placements = fixture.placements(1) => placements.remove(0),
        ended = answer => match ended.unwrap() {
            Ok(_) => panic!("the start answered before it placed its demo"),
            Err(error) => panic!("the start failed: {error:#}"),
        },
    }
}

async fn record(fixture: &Fixture, placement: &Placement) -> ExecutionId {
    let origin = shoal_terminal::sessions::Origin::created(
        shoal_terminal::sessions::HostName::Zmx,
        format!("session-{}", placement.demo.name),
    );
    let launch = placement.demo.clone().placed(origin);
    fixture
        .demo(&placement.workspace, launch)
        .await
        .execution_id
}

async fn run(fixture: &Fixture, execution: &ExecutionId) {
    let execution = execution.clone();
    (fixture.demos.store)
        .write(move |tx| crate::records::mark_run(tx, &execution))
        .await
        .unwrap();
}

fn granted(answer: Allocation<Box<Running>>) -> Box<Running> {
    match answer {
        Allocation::Granted(demo) => demo,
        Allocation::Busy(message) => panic!("busy: {message}"),
        Allocation::Approval(request) => panic!("waits for {request:?}"),
    }
}

fn failed(answer: Result<Allocation<Box<Running>>>) -> String {
    match answer {
        Ok(_) => panic!("the start succeeded"),
        Err(error) => error.to_string(),
    }
}

async fn state(fixture: &Fixture, launch: &str) -> Option<State> {
    records::find(&fixture.demos.store.state(), launch).map(|start| start.state)
}

#[tokio::test]
async fn a_start_answers_once_the_demo_it_placed_runs() {
    let (fixture, workspace) = configured().await;
    let mut answer = spawn(&fixture, &workspace, root(), start("launch"));
    let placement = placed(&fixture, &mut answer).await;
    assert_eq!(placement.demo.name, "site");
    assert_eq!(placement.command, ["npm", "run", "dev"]);
    assert!(placement.demo.environment.contains_key(PORT));
    let execution = record(&fixture, &placement).await;
    run(&fixture, &execution).await;
    let demo = granted(answer.await.unwrap().unwrap());
    assert_eq!(demo.launch.id, "launch");
    assert_eq!(state(&fixture, "launch").await, Some(State::Running));
}

#[tokio::test]
async fn a_start_replaces_the_running_demo_of_its_name_once_it_ends() {
    let (fixture, workspace) = configured().await;
    let mut earlier: Launch = crate::test_support::launch(None);
    earlier.id = "earlier".into();
    earlier.name = "site".into();
    let earlier = fixture.demo(&workspace.id, earlier).await.execution_id;
    let mut answer = spawn(&fixture, &workspace, root(), start("launch"));
    tokio::select! {
        () = fixture.stopping(&earlier) => {}
        ended = &mut answer => panic!("the start ended: {:?}", ended.unwrap().err()),
    }
    assert_eq!(fixture.asked_to_stop(), std::slice::from_ref(&earlier));
    let ended = earlier.clone();
    (fixture.demos.store)
        .write(move |tx| seeds::ended_execution(tx, &ended))
        .await
        .unwrap();
    let placement = placed(&fixture, &mut answer).await;
    let execution = record(&fixture, &placement).await;
    run(&fixture, &execution).await;
    assert_eq!(
        granted(answer.await.unwrap().unwrap()).execution_id,
        execution
    );
}

#[tokio::test]
async fn a_start_fails_with_what_its_worker_reports_and_answers_so_again() {
    let (fixture, workspace) = configured().await;
    let mut answer = spawn(&fixture, &workspace, root(), start("launch"));
    placed(&fixture, &mut answer).await;
    let selector = SpaceSelector::id(&workspace.id);
    (fixture.demos)
        .fail_start(
            &*fixture.daemon,
            &selector,
            "launch".into(),
            "no terminal host".into(),
        )
        .await
        .unwrap();
    let error = failed(answer.await.unwrap());
    assert!(error.contains("no terminal host"), "{error}");
    // As after a restart that cut off the answer.
    let again = spawn(&fixture, &workspace, root(), start("launch"));
    assert_eq!(failed(again.await.unwrap()), error);
    assert_eq!(fixture.placements(1).await.len(), 1);
}

#[tokio::test]
async fn a_start_whose_worker_did_not_start_answers_so_when_sent_again() {
    let (fixture, workspace) = configured().await;
    fixture.fail_placing();
    let first = spawn(&fixture, &workspace, root(), start("launch"));
    let error = failed(first.await.unwrap());
    assert!(error.contains("the worker did not start"), "{error}");
    let again = spawn(&fixture, &workspace, root(), start("launch"));
    assert_eq!(failed(again.await.unwrap()), error);
    assert_eq!(fixture.failed_placings(), 1);
}

#[tokio::test]
async fn a_wrapper_that_ends_unrun_fails_its_start_with_what_its_place_showed() {
    let (fixture, workspace) = configured().await;
    let mut first = spawn(&fixture, &workspace, root(), start("launch"));
    let placement = placed(&fixture, &mut first).await;
    first.abort();
    let execution = record(&fixture, &placement).await;
    fixture.show("error: no config\n\n");
    fixture
        .demos
        .execution_ending(&*fixture.daemon, &execution)
        .await;
    fixture.show("");
    let again = spawn(&fixture, &workspace, root(), start("launch"));
    let error = failed(again.await.unwrap());
    assert!(
        error.ends_with("did not start:\nerror: no config"),
        "{error}"
    );
}

#[tokio::test]
async fn a_start_sent_again_waits_for_the_demo_it_placed_whatever_the_config_says() {
    let (fixture, workspace) = configured().await;
    let mut first = spawn(&fixture, &workspace, root(), start("launch"));
    let placement = placed(&fixture, &mut first).await;
    // The client's connection closed with the daemon's restart, and the
    // only configured demo is now another.
    first.abort();
    fixture.unconfigure("site");
    fixture.configure("web", web(&["serve"]));
    let execution = record(&fixture, &placement).await;
    let again = spawn(&fixture, &workspace, root(), start("launch"));
    run(&fixture, &execution).await;
    let demo = granted(again.await.unwrap().unwrap());
    assert_eq!(
        (demo.launch.name.as_str(), demo.execution_id),
        ("site", execution)
    );
    assert_eq!(fixture.placements(1).await.len(), 1);
}

#[tokio::test]
async fn a_start_sent_again_after_its_start_was_forgotten_finds_its_running_demo() {
    let (fixture, workspace) = configured().await;
    let mut first = spawn(&fixture, &workspace, root(), start("launch"));
    let placement = placed(&fixture, &mut first).await;
    let execution = record(&fixture, &placement).await;
    run(&fixture, &execution).await;
    granted(first.await.unwrap().unwrap());
    let forget = (fixture.demos.store).write(|tx| {
        records::forget(tx, "launch");
        Ok(())
    });
    forget.await.unwrap();
    fixture.unconfigure("site");
    let again = spawn(&fixture, &workspace, root(), start("launch"));
    assert_eq!(
        granted(again.await.unwrap().unwrap()).execution_id,
        execution
    );
}

#[tokio::test]
async fn a_later_start_of_the_name_takes_the_place_of_one_still_placing() {
    let (fixture, workspace) = configured().await;
    let mut first = spawn(&fixture, &workspace, root(), start("first"));
    placed(&fixture, &mut first).await;
    let mut second = spawn(&fixture, &workspace, root(), start("second"));
    let error = failed(first.await.unwrap());
    assert!(error.contains("took its place"), "{error}");
    let placement = tokio::select! {
        mut placements = fixture.placements(2) => placements.remove(1),
        ended = &mut second => panic!("the start ended: {:?}", ended.unwrap().err()),
    };
    assert_eq!(placement.demo.id, "second");
    let mut late = placement.demo.clone();
    late.id = "first".into();
    let registered = record_launch(&fixture, &workspace, late).await;
    assert!(registered.is_err());
    let execution = record(&fixture, &placement).await;
    run(&fixture, &execution).await;
    assert_eq!(
        granted(second.await.unwrap().unwrap()).execution_id,
        execution
    );
}

#[tokio::test]
async fn starts_of_one_name_in_two_workspaces_each_answer_their_own_demo() {
    let (fixture, first) = configured().await;
    let second = fixture.workspace("second").await;
    let mut ours = spawn(&fixture, &first, root(), start("ours"));
    let mut theirs = spawn(&fixture, &second, root(), start("theirs"));
    let placements = tokio::select! {
        placements = fixture.placements(2) => placements,
        ended = &mut ours => panic!("our start ended: {:?}", ended.unwrap().err()),
        ended = &mut theirs => panic!("their start ended: {:?}", ended.unwrap().err()),
    };
    let mut executions = BTreeMap::new();
    for placement in &placements {
        let execution = record(&fixture, placement).await;
        executions.insert(placement.demo.id.clone(), execution);
    }
    run(&fixture, &executions["theirs"]).await;
    let demo = granted(theirs.await.unwrap().unwrap());
    assert_eq!(demo.execution_id, executions["theirs"]);
    assert_eq!(state(&fixture, "ours").await, Some(State::Placing));
    run(&fixture, &executions["ours"]).await;
    let demo = granted(ours.await.unwrap().unwrap());
    assert_eq!(demo.execution_id, executions["ours"]);
}

#[tokio::test]
async fn a_waiting_request_wakes_only_for_its_start_or_its_name() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let other = fixture.workspace("second").await;
    let store = &fixture.demos.store;
    let mut outcome = store.watch_records([records::interest("ours")]);
    let mut replacement =
        store.watch_records([crate::records::name_interest(&workspace.id, "site")]);
    let waiting = (watches::wait(&mut outcome), watches::wait(&mut replacement));
    expired(&fixture, &other, "theirs", "site").await;
    let mut theirs: Launch = crate::test_support::launch(None);
    (theirs.id, theirs.name) = ("theirs".into(), "site".into());
    fixture.demo(&other.id, theirs).await;
    let mut tui: Launch = crate::test_support::launch(None);
    (tui.id, tui.name) = ("tui".into(), "tui".into());
    fixture.demo(&workspace.id, tui).await;
    assert_eq!((waiting.0.wakes(), waiting.1.wakes()), (0, 0));
    drop(waiting);
    let waiting = (watches::wait(&mut outcome), watches::wait(&mut replacement));
    let mut site: Launch = crate::test_support::launch(None);
    (site.id, site.name) = ("earlier".into(), "site".into());
    fixture.demo(&workspace.id, site).await;
    assert_eq!(waiting.0.wakes(), 0);
    assert_ne!(waiting.1.wakes(), 0);
    drop(waiting);
    let waiting = watches::wait(&mut outcome);
    expired(&fixture, &workspace, "ours", "app").await;
    assert_ne!(waiting.wakes(), 0);
}

#[tokio::test]
async fn a_stop_fails_a_start_still_placing_and_refuses_its_wrapper() {
    let (fixture, workspace) = configured().await;
    let mut answer = spawn(&fixture, &workspace, root(), start("launch"));
    let placement = placed(&fixture, &mut answer).await;
    let selector = SpaceSelector::id(&workspace.id);
    let stopped = (fixture.demos).stop(&*fixture.daemon, &selector, Some("site".into()));
    stopped.await.unwrap();
    let error = failed(answer.await.unwrap());
    assert!(error.contains("stopped before it ran"), "{error}");
    let registered = record_launch(&fixture, &workspace, placement.demo).await;
    assert!(registered.is_err());
}

#[tokio::test]
async fn a_planned_stop_fails_a_start_still_placing_and_refuses_its_wrapper() {
    let (fixture, workspace) = configured().await;
    let mut answer = spawn(&fixture, &workspace, root(), start("launch"));
    let placement = placed(&fixture, &mut answer).await;
    let id = workspace.id.clone();
    let planned = (fixture.demos.store).write(move |tx| crate::stops::plan(tx, &id));
    drop(planned.await.unwrap());
    let error = failed(answer.await.unwrap());
    assert!(error.contains("stopped before it ran"), "{error}");
    let registered = record_launch(&fixture, &workspace, placement.demo).await;
    assert!(registered.is_err());
}

async fn record_launch(fixture: &Fixture, workspace: &Workspace, demo: Unplaced) -> Result<()> {
    let origin = shoal_terminal::sessions::Origin::created(
        shoal_terminal::sessions::HostName::Zmx,
        "late".into(),
    );
    let launch = demo.placed(origin);
    let space = workspace.id.clone();
    (fixture.demos.store)
        .write(move |tx| {
            let execution = ExecutionId::generate();
            let run = shoal_protocol::test_support::execution(execution.as_str(), space.as_str());
            seeds::execution(tx, &run)?;
            crate::records::record(tx, &execution, &space, &launch)
        })
        .await
}

#[tokio::test]
async fn a_scoped_start_tells_its_coordinator_how_to_open_the_demo() {
    let (fixture, workspace) = configured().await;
    let caller = Caller::of_space(workspace.id.clone());
    let mut answer = spawn(&fixture, &workspace, caller, start("launch"));
    let placement = placed(&fixture, &mut answer).await;
    let execution = record(&fixture, &placement).await;
    run(&fixture, &execution).await;
    granted(answer.await.unwrap().unwrap());
    let opening = format!(
        "shoal demo open site --workspace {}",
        Selector::from(workspace.number)
    );
    let told = fixture.told(1).await;
    assert!(
        matches!(&told[..], [message] if message.contains(&opening)),
        "{told:?}"
    );
}

#[tokio::test]
async fn a_start_whose_client_hangs_up_ends_once_it_placed_its_demo() {
    let (fixture, workspace) = configured().await;
    let (connected, client) = tokio::sync::watch::channel(());
    let mut answer = spawn_for(&fixture, &workspace, root(), start("launch"), client, ());
    placed(&fixture, &mut answer).await;
    drop(connected);
    let error = failed(answer.await.unwrap());
    assert!(error.contains("hung up"), "{error}");
    assert_eq!(state(&fixture, "launch").await, Some(State::Placing));
}

async fn expired(fixture: &Fixture, workspace: &Workspace, launch: &str, name: &str) -> Placement {
    let placed = Placed {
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
    };
    let start = Start {
        launch: launch.into(),
        workspace: workspace.id.clone(),
        name: name.into(),
        state: State::Placing,
        changed_at: UnixTime::now() - decide::LIMIT - std::time::Duration::from_secs(1),
        placed: placed.clone(),
        place: None,
    };
    let begun = (fixture.demos.store).write(move |tx| {
        let follow_ups = records::begin(tx, &start, Effect::Place)?;
        Ok(!follow_ups.is_empty())
    });
    assert!(begun.await.unwrap());
    placement(&Start {
        launch: launch.into(),
        workspace: workspace.id.clone(),
        name: name.into(),
        state: State::Placing,
        changed_at: UnixTime::now(),
        placed,
        place: None,
    })
}

#[tokio::test]
async fn a_timeout_fails_an_expired_start_only_while_its_demo_is_not_recorded() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let recorded = expired(&fixture, &workspace, "recorded", "site").await;
    record(&fixture, &recorded).await;
    let error = "the demo did not start";
    (fixture.demos.time_out("recorded", error.into()))
        .await
        .unwrap();
    assert_eq!(state(&fixture, "recorded").await, Some(State::Placing));
    expired(&fixture, &workspace, "late", "tui").await;
    fixture.demos.time_out("late", error.into()).await.unwrap();
    assert_eq!(
        state(&fixture, "late").await,
        Some(State::Failed(error.into()))
    );
}

async fn simulator_demo() -> (Fixture, Workspace) {
    let (fixture, workspace) = configured().await;
    fixture.configure(
        "app",
        Demo {
            cmd: vec!["./run".into()],
            preset: Some(Preset::Simulator),
            open: None,
            scheme: None,
            viewer: None,
            ports: None,
        },
    );
    (fixture, workspace)
}

fn queued(launch: &str) -> Asked {
    Asked {
        name: Some("app".into()),
        queue: true,
        ..start(launch)
    }
}

#[tokio::test]
async fn a_queued_start_waits_for_a_busy_simulator_then_places_its_demo_on_it() {
    let (fixture, workspace) = simulator_demo().await;
    let mut answer = spawn(&fixture, &workspace, root(), queued("launch"));
    fixture.simulator_requests(2).await;
    assert!(fixture.placements(0).await.is_empty());
    fixture.grant_simulator();
    let placement = placed(&fixture, &mut answer).await;
    let udid = placement
        .demo
        .environment
        .get(shoal_protocol::demos::SIM_UDID);
    assert_eq!(udid.map(String::as_str), Some("UDID-1"));
}

#[tokio::test]
async fn a_start_without_queue_answers_busy_for_a_busy_simulator() {
    let (fixture, workspace) = simulator_demo().await;
    let unqueued = Asked {
        queue: false,
        ..queued("launch")
    };
    let answer = spawn(&fixture, &workspace, root(), unqueued);
    assert!(matches!(
        answer.await.unwrap().unwrap(),
        Allocation::Busy(_)
    ));
    assert_eq!(state(&fixture, "launch").await, None);
}

#[tokio::test]
async fn a_queued_start_whose_client_hangs_up_while_the_simulator_is_busy_records_nothing() {
    let (fixture, workspace) = simulator_demo().await;
    let (connected, client) = tokio::sync::watch::channel(());
    let answer = spawn_for(&fixture, &workspace, root(), queued("launch"), client, ());
    fixture.simulator_requests(1).await;
    drop(connected);
    let error = failed(answer.await.unwrap());
    assert!(error.contains("hung up"), "{error}");
    assert_eq!(state(&fixture, "launch").await, None);
    assert!(fixture.placements(0).await.is_empty());
}

#[test]
fn a_start_from_no_place_names_none_for_its_worker() {
    let origin = shoal_core::env::ORIGIN;
    let none = terminal_env(
        Some(BTreeMap::from([("SHOAL_OUTPUT".into(), "text".into())])),
        &Default::default(),
    );
    assert_eq!(none.get(origin).map(String::as_str), Some("null"));
    let place = r#"{"host":"zmx","place":"desk"}"#;
    let from = terminal_env(
        Some(BTreeMap::from([(origin.into(), place.into())])),
        &Default::default(),
    );
    assert_eq!(from.get(origin).map(String::as_str), Some(place));
}

#[tokio::test]
async fn the_machine_s_own_work_starts_no_demo() {
    let (fixture, workspace) = configured().await;
    fixture.below_system(&workspace.id);
    let answer = spawn(&fixture, &workspace, root(), start("first"));
    let refused = failed(answer.await.unwrap());
    assert!(refused.contains("starts no demos"), "{refused}");
}
