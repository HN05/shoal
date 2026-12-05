use std::time::Duration;

use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;

/// Starts as their records keep them, which take every part of their
/// shape.
pub(super) fn starts() -> Vec<StoredStart> {
    let starts = serde_json::json!([
        {
            "launch_id": "launch-0", "workspace_id": "work", "name": "demo-0", "state": "placing",
            "changed_at": 1795721037,
            "place": {
                "host": "zmx", "group": "shoal", "place": "first-site",
                "data": {"socket": "/run/zmx"}, "owned": true, "instance": "16435:1795721037",
                "nested": {"host": "herdr", "group": "shoal", "place": "pane-1",
                    "data": {"socket": "/run/herdr"}, "owned": true, "instance": "1",
                    "nested": {"host": "rex"}},
            },
            "preset": "web", "open": ["sh", "-c", "open $PORT"], "scheme": "https",
            "environment": {"PORT": "49200"}, "command": ["npm", "run", "dev"],
            "env": {"SHOAL_ORIGIN": "null", "SHOAL_OUTPUT": "text"}, "tells": "agent-space",
        },
        {
            "launch_id": "launch-1", "workspace_id": "work", "name": "demo-1", "state": "placing",
            "changed_at": 1795721037, "place": {"host": "tmux"},
            "preset": "simulator", "viewer_command": ["serve-sim", "{udid}"],
            "environment": {"SHOAL_SIM_UDID": "UDID-1"}, "command": ["./run"],
        },
        {
            "launch_id": "launch-2", "workspace_id": "work", "name": "demo-2", "state": "placing",
            "changed_at": 1, "place": {"host": "zellij"},
            "preset": "server", "scheme": "http", "command": ["./serve"],
        },
        {"launch_id": "launch-3", "workspace_id": "work", "name": "demo-3", "state": "placing", "changed_at": 1, "place": {"host": "terminal"}, "command": ["cargo", "run"]},
        {"launch_id": "launch-4", "workspace_id": "work", "name": "demo-4", "state": "placing", "changed_at": 1, "place": {"host": "herdr"}, "command": ["cargo", "run"]},
        {"launch_id": "launch-5", "workspace_id": "work", "name": "demo-5", "state": "placing", "changed_at": 1, "place": {"host": "rex"}, "command": ["cargo", "run"]},
        {"launch_id": "launch-6", "workspace_id": "work", "name": "demo-6", "state": "placing", "changed_at": 1, "command": ["cargo", "run"]},
        {"launch_id": "launch-7", "workspace_id": "work", "name": "demo-6", "state": "running", "changed_at": 2, "command": ["cargo", "run"]},
        {
            "launch_id": "launch-8", "workspace_id": "work", "name": "demo-6", "state": "failed",
            "error": "no host", "changed_at": 3, "command": ["cargo", "run"],
        },
    ]);
    serde_json::from_value(starts).unwrap()
}

fn workspace(tx: &Write<'_>) -> SpaceId {
    let repository = shoal_protocol::test_support::repository("repo", "/repo".as_ref());
    seeds::repository(tx, &repository).unwrap();
    let workspace =
        shoal_protocol::test_support::workspace("first", "repo", "first", "/first".as_ref());
    seeds::workspace(tx, &workspace).unwrap();
    workspace.id
}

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
                preset: Some(Preset::Web),
                open: None,
                scheme: None,
                viewer_command: None,
                environment: BTreeMap::from([("PORT".into(), "49200".into())]),
            },
            command: vec!["serve".into()],
            env: BTreeMap::new(),
            tells: Some(SpaceId::from("agent")),
        },
        place: None,
    }
}

/// Whether `start` was recorded, which starts its placement.
fn began(tx: &Write<'_>, start: &Start) -> bool {
    !begin(tx, start, Effect::Place).unwrap().is_empty()
}

/// Whether the start of `launch` moved from placing to running at `at`,
/// which tells the space above.
fn ran(tx: &Write<'_>, launch: &str, at: UnixTime) -> bool {
    let moved = transition(
        tx,
        launch,
        Step::Placing,
        &State::Running,
        Some(Effect::Announce),
        at,
    );
    !moved.unwrap().is_empty()
}

#[test]
fn a_start_keeps_what_it_places_and_moves_only_from_the_state_it_is_in() {
    let mut db = migrated_with(crate::stand_in::TESTED).unwrap();
    let tx = write_with(&mut db, crate::stand_in::TESTED).unwrap();
    let workspace = workspace(&tx);
    let at = UnixTime::now();
    let placing = start(&workspace, "first", "site", State::Placing, at);
    assert!(began(&tx, &placing));
    // A start of the same launch recorded before stays.
    let again = start(&workspace, "first", "site", State::Running, at);
    assert!(!began(&tx, &again));
    assert_eq!(find(&tx.state(), "first"), Some(placing.clone()));
    assert_eq!(claiming(&tx.state()), std::slice::from_ref(&placing));
    assert_eq!(
        claim(&tx.state(), &workspace, "site"),
        Some(placing.clone())
    );
    let later = at + Duration::from_secs(5);
    assert!(ran(&tx, "first", later));
    // It left `placing`, so a failure out of it no longer applies.
    fail(&tx, "first", Step::Placing, "timed out".into(), later).unwrap();
    let running = Start {
        state: State::Running,
        changed_at: later,
        ..placing
    };
    assert_eq!(find(&tx.state(), "first"), Some(running));
    assert_eq!(claim(&tx.state(), &workspace, "site"), None);
}

#[test]
fn only_one_start_claims_a_name_until_it_runs_or_fails() {
    let mut db = migrated_with(crate::stand_in::TESTED).unwrap();
    let tx = write_with(&mut db, crate::stand_in::TESTED).unwrap();
    let workspace = workspace(&tx);
    let at = UnixTime::now();
    assert!(began(
        &tx,
        &start(&workspace, "first", "site", State::Placing, at)
    ));
    tx.commit().unwrap();
    let second = || start(&workspace, "second", "site", State::Placing, at);
    let tx = write_with(&mut db, crate::stand_in::TESTED).unwrap();
    assert!(began(&tx, &second()));
    let error = format!("{:#}", tx.commit().unwrap_err());
    assert!(error.contains("claims"), "{error}");
    let tx = write_with(&mut db, crate::stand_in::TESTED).unwrap();
    fail(&tx, "first", Step::Placing, "superseded".into(), at).unwrap();
    assert!(began(&tx, &second()));
    assert_eq!(claiming(&tx.state()).len(), 1);
    tx.commit().unwrap();
}

#[test]
fn starts_that_ran_or_failed_go_once_kept_long_enough() {
    let mut db = migrated_with(crate::stand_in::TESTED).unwrap();
    let tx = write_with(&mut db, crate::stand_in::TESTED).unwrap();
    let workspace = workspace(&tx);
    let at = UnixTime::now();
    let ran = start(&workspace, "ran", "site", State::Running, at);
    let failed = start(
        &workspace,
        "failed",
        "tui",
        State::Failed("no host".into()),
        at,
    );
    let placing = start(&workspace, "placing", "web", State::Placing, at);
    for start in [&ran, &failed, &placing] {
        assert!(began(&tx, start));
    }
    forget_ended(&tx, at);
    assert!(find(&tx.state(), "ran").is_some());
    forget_ended(&tx, at + Duration::from_secs(1));
    assert_eq!(find(&tx.state(), "ran"), None);
    assert_eq!(find(&tx.state(), "failed"), None);
    assert_eq!(find(&tx.state(), "placing"), Some(placing));
}

#[test]
fn a_wrapper_registers_only_while_its_start_places_its_demo() {
    let mut db = migrated_with(crate::stand_in::TESTED).unwrap();
    let tx = write_with(&mut db, crate::stand_in::TESTED).unwrap();
    let workspace = workspace(&tx);
    let at = UnixTime::now();
    assert!(began(
        &tx,
        &start(&workspace, "placing", "site", State::Placing, at)
    ));
    let failed = start(
        &workspace,
        "failed",
        "tui",
        State::Failed("timed out".into()),
        at,
    );
    assert!(began(&tx, &failed));
    let register = |id: &str, launch_id: &str, name: &str| {
        let execution = shoal_protocol::test_support::execution(id, workspace.as_str());
        seeds::execution(&tx, &execution).unwrap();
        let mut launch = crate::test_support::launch(None);
        launch.id = launch_id.into();
        launch.name = name.into();
        crate::records::record(&tx, &execution.id, &workspace, &launch)
    };
    let error = register("late", "another", "site").unwrap_err().to_string();
    assert!(error.contains("took its place"), "{error}");
    let error = register("gave-up", "failed", "tui")
        .unwrap_err()
        .to_string();
    assert!(error.contains("ended already"), "{error}");
    assert!(register("placed", "placing", "site").is_ok());
}

#[test]
fn a_start_keeps_the_place_its_worker_opened_while_it_places() {
    let mut db = migrated_with(crate::stand_in::TESTED).unwrap();
    let tx = write_with(&mut db, crate::stand_in::TESTED).unwrap();
    let workspace = workspace(&tx);
    let at = UnixTime::now();
    assert!(began(
        &tx,
        &start(&workspace, "first", "site", State::Placing, at)
    ));
    let origin = Origin::created(shoal_protocol::sessions::HostName::Zmx, "site".into());
    placed_in(&tx, "first", origin.clone()).unwrap();
    assert_eq!(
        find(&tx.state(), "first").unwrap().place,
        Some(origin.clone())
    );
    // A start that ran keeps no later place.
    assert!(ran(&tx, "first", at));
    let other = Origin::created(shoal_protocol::sessions::HostName::Zmx, "other".into());
    placed_in(&tx, "first", other).unwrap();
    assert_eq!(find(&tx.state(), "first").unwrap().place, Some(origin));
}
