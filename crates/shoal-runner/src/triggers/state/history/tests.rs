use shoal_protocol::triggers::RunOrigin;

use super::*;
use crate::time::UnixTime;

fn run(outcome: RunOutcome, space: Option<&str>) -> TriggerRun {
    TriggerRun {
        at: UnixTime::from_seconds(0),
        origin: RunOrigin::Source,
        outcome,
        reason: None,
        space_id: space.map(Into::into),
        queue_entry: None,
        item: None,
    }
}

/// `count` runs with IDs from `count` down to 1, newest first, each made
/// by `make` from its ID.
fn runs(count: i64, make: impl Fn(i64) -> TriggerRun) -> Vec<(i64, TriggerRun)> {
    (1..=count).rev().map(|id| (id, make(id))).collect()
}

#[test]
fn the_history_drops_the_oldest_runs_beyond_its_length() {
    let runs = runs(HISTORY + 2, |_| run(RunOutcome::Skipped, None));
    assert_eq!(pruned(&runs), [2, 1]);
}

#[test]
fn the_history_keeps_an_old_queued_run_and_the_last_that_started_something() {
    let runs = runs(HISTORY + 4, |id| match id {
        1 => run(RunOutcome::Queued, Some("waited")),
        2 => run(RunOutcome::Started, Some("older")),
        3 => run(RunOutcome::Started, Some("last")),
        _ => run(RunOutcome::Skipped, None),
    });
    assert_eq!(pruned(&runs), [4, 2]);
}

#[test]
fn the_history_keeps_an_old_launching_run() {
    let runs = runs(HISTORY + 2, |id| match id {
        1 => run(RunOutcome::Launching, None),
        _ => run(RunOutcome::Skipped, None),
    });
    assert_eq!(pruned(&runs), [2]);
}

#[test]
fn the_last_started_run_is_the_newest_that_launched_something() {
    let runs = vec![
        (4, run(RunOutcome::Started, None)),
        (3, run(RunOutcome::Failed, Some("failed"))),
        (2, run(RunOutcome::Started, Some("started"))),
        (1, run(RunOutcome::Started, Some("older"))),
    ];
    assert_eq!(
        last_started(&runs),
        Some((2, Started::Space("started".into())))
    );
}
