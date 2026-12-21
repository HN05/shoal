use shoal_protocol::{byte_counts::ByteCount, model::Reservation, state::QueueKind};

use super::*;

fn build(name: &str, kind: QueueKind, runs: Option<&str>) -> RunningBuild {
    RunningBuild {
        kind,
        repository_id: "repo".into(),
        space_id: name.to_owned().into(),
        name: name.parse().unwrap(),
        runs: runs.map(str::to_owned),
        reservation: Reservation {
            holds: ByteCount(2 << 30),
            reserves: ByteCount(1 << 30),
            predicted_from: Some(3),
        },
        machine: None,
        repository: None,
    }
}

#[test]
fn running_builds_list_under_a_heading_with_their_space_and_what_they_reserve() {
    let running = [
        build("ui", QueueKind::Command, Some("test")),
        build("seed", QueueKind::SeedBuild, None),
    ];
    let numbers = SpaceNumbers::from([("ui".into(), 12.into())]);
    let running: Vec<&RunningBuild> = running.iter().collect();
    let lines = running_build_lines("Running".into(), &running, &numbers, Palette::stdout(true));
    assert_eq!(
        lines,
        [
            "Running",
            "s12  ui    test        holds 2.0 GiB, reserves 1.0 GiB more, predicted from 3 earlier runs",
            "     seed  seed_build  holds 2.0 GiB, reserves 1.0 GiB more, predicted from 3 earlier runs",
        ]
    );
}

#[test]
fn nothing_running_lists_nothing() {
    let lines = running_build_lines(
        "Running".into(),
        &[],
        &SpaceNumbers::new(),
        Palette::stdout(true),
    );
    assert!(lines.is_empty());
}
