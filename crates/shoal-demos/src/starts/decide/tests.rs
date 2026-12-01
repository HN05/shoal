use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::Unplaced;

use super::*;
use crate::starts::records::Placed;

const LAUNCH: &str = "ours";

fn start(state: State, changed_at: UnixTime) -> Start {
    Start {
        launch: LAUNCH.into(),
        workspace: SpaceId::from("first"),
        name: "app".into(),
        state,
        changed_at,
        placed: Placed {
            demo: Unplaced {
                id: LAUNCH.into(),
                name: "app".into(),
                preset: None,
                open: None,
                scheme: None,
                viewer_command: None,
                environment: BTreeMap::new(),
            },
            command: vec!["serve".into()],
            env: BTreeMap::new(),
            tells: None,
        },
    }
}

fn recorded(execution: &str, launch: &str, has_run: bool) -> Recorded {
    let mut demo = crate::test_support::launch(None);
    demo.id = launch.into();
    Recorded {
        workspace_id: SpaceId::from("first"),
        execution_id: ExecutionId::from(execution),
        started_at: UnixTime::now(),
        launch: demo,
        has_run,
    }
}

#[test]
fn a_start_replaces_the_running_demo_of_its_name_or_places_its_own() {
    let old = ExecutionId::from("old");
    assert_eq!(
        begin(Some(old.clone())),
        (State::Replacing(old.clone()), Effect::Stop(old))
    );
    assert_eq!(begin(None), (State::Placing, Effect::Place));
}

#[test]
fn a_replacing_start_places_its_demo_once_the_replaced_one_goes() {
    let now = UnixTime::now();
    let replacing = start(State::Replacing(ExecutionId::from("old")), now);
    let still = [recorded("old", "theirs", true)];
    assert_eq!(advance(&replacing, &still, now), None);
    assert_eq!(deadline(&replacing), Some(now + LIMIT));
    let gone = [recorded("other", "another", true)];
    assert_eq!(
        advance(&replacing, &gone, now),
        Some(Move::To(State::Placing, Some(Effect::Place)))
    );
    let late = advance(&replacing, &still, now + LIMIT);
    assert!(
        matches!(&late, Some(Move::To(State::Failed(error), None)) if error.contains("still stopping")),
        "{late:?}"
    );
}

#[test]
fn a_placing_start_runs_once_its_demo_ran_its_command() {
    let now = UnixTime::now();
    let placing = start(State::Placing, now);
    assert_eq!(advance(&placing, &[], now), None);
    let unrun = [recorded("new", LAUNCH, false)];
    assert_eq!(advance(&placing, &unrun, now), None);
    let ran = [recorded("new", LAUNCH, true)];
    assert_eq!(
        advance(&placing, &ran, now),
        Some(Move::To(State::Running, Some(Effect::Announce)))
    );
    // Another launch's demo of its name is not its own.
    let theirs = [recorded("other", "theirs", true)];
    assert_eq!(advance(&placing, &theirs, now), None);
}

#[test]
fn a_placing_start_times_out_with_the_launch_it_recorded() {
    let began = UnixTime::now();
    let placing = start(State::Placing, began);
    let unrun = [recorded("new", LAUNCH, false)];
    let launch = Box::new(unrun[0].launch.clone());
    assert_eq!(
        advance(&placing, &unrun, began + LIMIT),
        Some(Move::TimedOut(Some(launch)))
    );
    assert_eq!(
        advance(&placing, &[], began + LIMIT),
        Some(Move::TimedOut(None))
    );
}

#[test]
fn a_start_that_ran_or_failed_stays_as_it_is() {
    let now = UnixTime::now();
    for state in [State::Running, State::Failed("no host".into())] {
        let ended = start(state, now);
        assert_eq!(advance(&ended, &[], now + LIMIT), None);
        assert_eq!(deadline(&ended), None);
    }
}

#[test]
fn a_demo_that_did_not_start_shows_its_last_lines() {
    let lines: Vec<_> = (1..=25).map(|n| format!("line {n}")).collect();
    let screen = format!("{}\n\n", lines.join("\n"));
    let message = Failure::NotStarted.message("tui", &screen);
    assert!(
        message.starts_with("demo tui did not start:\nline 6\n") && message.ends_with("line 25"),
        "{message}"
    );
    assert_eq!(
        Failure::NotStarted.message("tui", ""),
        "demo tui did not start"
    );
}

#[test]
fn a_request_stops_the_running_demo_of_its_name_and_waits_for_it_to_end() {
    let now = UnixTime::now();
    assert_eq!(replacement(None, None, now), Replacement::Done);
    let old = ExecutionId::from("old");
    assert_eq!(
        replacement(Some(&old), None, now),
        Replacement::Stop(old.clone())
    );
    assert_eq!(
        replacement(Some(&old), Some((&old, now)), now),
        Replacement::Wait { until: now + LIMIT }
    );
    assert_eq!(
        replacement(Some(&old), Some((&old, now)), now + LIMIT),
        Replacement::Fail
    );
    // Another demo that took the name since is stopped too.
    let newer = ExecutionId::from("newer");
    assert_eq!(
        replacement(Some(&newer), Some((&old, now)), now),
        Replacement::Stop(newer)
    );
}
