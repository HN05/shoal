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
        place: None,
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
fn a_request_records_its_start_only_while_no_demo_has_its_name() {
    assert_eq!(begin(false), Some((State::Placing, Effect::Place)));
    assert_eq!(begin(true), None);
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
    let theirs = [recorded("other", "theirs", true)];
    assert_eq!(advance(&placing, &theirs, now), None);
}

#[test]
fn a_placing_start_times_out_only_while_its_demo_is_not_recorded() {
    let began = UnixTime::now();
    let placing = start(State::Placing, began);
    let until = Some(began + LIMIT);
    assert_eq!(check(&placing, &[], began), Check::Wait { until });
    assert_eq!(
        advance(&placing, &[], began + LIMIT),
        Some(Move::TimedOut(None))
    );
    let unrun = [recorded("new", LAUNCH, false)];
    let waits = check(&placing, &unrun, began + LIMIT);
    assert_eq!(waits, Check::Wait { until: None });
    assert_eq!(advance(&placing, &unrun, began + LIMIT), None);
    let theirs = [recorded("other", "theirs", false)];
    assert_eq!(
        advance(&placing, &theirs, began + LIMIT),
        Some(Move::TimedOut(None))
    );
}

#[test]
fn a_placing_start_whose_wrapper_never_recorded_times_out_with_its_place() {
    let began = UnixTime::now();
    let origin = shoal_protocol::sessions::Origin::created(
        shoal_protocol::sessions::HostName::Zmx,
        "app".into(),
    );
    let placing = Start {
        place: Some(origin.clone()),
        ..start(State::Placing, began)
    };
    let launch = placing.placed.demo.clone().placed(origin);
    assert_eq!(
        advance(&placing, &[], began + LIMIT),
        Some(Move::TimedOut(Some(Box::new(launch))))
    );
}

#[test]
fn a_start_that_ran_or_failed_stays_until_kept_long_enough() {
    let now = UnixTime::now();
    for state in [State::Running, State::Failed("no host".into())] {
        let ended = start(state, now);
        assert_eq!(advance(&ended, &[], now + LIMIT), None);
        let until = Some(now + KEPT);
        assert_eq!(check(&ended, &[], now + LIMIT), Check::Wait { until });
        assert_eq!(check(&ended, &[], now + KEPT), Check::Forget);
    }
}

#[test]
fn a_placing_start_moves_when_checked_once_its_demo_ran() {
    let now = UnixTime::now();
    let placing = start(State::Placing, now);
    let ran = [recorded("new", LAUNCH, true)];
    assert_eq!(
        check(&placing, &ran, now),
        Check::Move(Move::To(State::Running, Some(Effect::Announce)))
    );
}

#[test]
fn a_stop_fails_a_start_that_claims_its_name_until_its_demo_is_recorded() {
    let placing = start(State::Placing, UnixTime::now());
    let reach = Reach {
        workspace: Some(SpaceId::from("first")),
        name: Some("app".into()),
    };
    assert!(stops_start(&placing, &[], &reach));
    assert!(stops_start(&placing, &[], &Reach::default()));
    let recorded = [recorded("new", LAUNCH, false)];
    assert!(!stops_start(&placing, &recorded, &reach));
    let other = Reach {
        name: Some("web".into()),
        ..reach.clone()
    };
    assert!(!stops_start(&placing, &[], &other));
    let elsewhere = Reach {
        workspace: Some(SpaceId::from("second")),
        ..reach.clone()
    };
    assert!(!stops_start(&placing, &[], &elsewhere));
    let ended = start(State::Failed("no host".into()), UnixTime::now());
    assert!(!stops_start(&ended, &[], &reach));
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
    let newer = ExecutionId::from("newer");
    assert_eq!(
        replacement(Some(&newer), Some((&old, now)), now),
        Replacement::Stop(newer)
    );
}
