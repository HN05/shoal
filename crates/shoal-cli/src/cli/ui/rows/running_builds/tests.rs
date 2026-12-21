use shoal_protocol::{
    byte_counts::ByteCount,
    model::{CountedAt, PredictedEnd, Reservation},
    state::QueueKind,
    time::UnixTime,
};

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
            counted_at: CountedAt::Prediction { runs: 3 },
        },
        end: None,
        machine: None,
        repository: None,
    }
}

#[test]
fn running_builds_list_under_a_heading_with_their_space_end_and_what_they_reserve() {
    let ends = UnixTime::from_seconds(1_700_000_000);
    let running = [
        RunningBuild {
            end: Some(PredictedEnd::By { at: ends }),
            ..build("ui", QueueKind::Command, Some("test"))
        },
        build("seed", QueueKind::SeedBuild, None),
        RunningBuild {
            end: Some(PredictedEnd::Paused),
            ..build("api", QueueKind::Command, Some("lint"))
        },
    ];
    let numbers = SpaceNumbers::from([("ui".into(), 12.into())]);
    let running: Vec<&RunningBuild> = running.iter().collect();
    let lines = running_build_lines("Running".into(), &running, &numbers, Palette::stdout(true));
    let reserves =
        "holds 2.0 GiB, reserves 1.0 GiB more, counted at its prediction from 3 earlier runs";
    let ends = format!("ends by {}", ends.local_minutes());
    let unknown = "no predicted end";
    let width = ends.len().max(unknown.len());
    assert_eq!(
        lines,
        [
            "Running".to_owned(),
            format!("s12  ui    test        {ends:width$}  {reserves}"),
            format!("     seed  seed_build  {unknown:width$}  {reserves}"),
            format!("     api   lint        {:width$}  {reserves}", "paused"),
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
