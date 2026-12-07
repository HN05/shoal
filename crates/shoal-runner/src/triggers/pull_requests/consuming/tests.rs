use shoal_protocol::triggers::RunOrigin;

use super::*;

pub(super) fn consuming() -> Vec<StoredConsuming> {
    vec![StoredConsuming {
        since: UnixTime::from_seconds(1_700_000_000),
    }]
}

fn pr(number: u32) -> ItemRef {
    format!("https://forge.example/team/repo/pulls/{number}")
        .parse()
        .unwrap()
}

fn run(number: u32, at: i64, outcome: RunOutcome) -> TriggerRun {
    TriggerRun {
        at: UnixTime::from_seconds(at),
        origin: RunOrigin::Source,
        outcome,
        reason: None,
        space_id: None,
        queue_entry: None,
        item: Some(pr(number)),
    }
}

#[test]
fn a_label_no_run_took_fires() {
    assert_eq!(
        step(&pr(7), None, &[run(7, 100, RunOutcome::Started)]),
        Step::Fire
    );
    // Begun, but its run was never recorded, as after a crash.
    assert_eq!(
        step(&pr(7), Some(UnixTime::from_seconds(200)), &[]),
        Step::Fire
    );
}

#[test]
fn a_label_a_run_took_since_it_began_only_goes() {
    let since = Some(UnixTime::from_seconds(200));
    for outcome in [
        RunOutcome::Started,
        RunOutcome::Queued,
        RunOutcome::Duplicate,
    ] {
        assert_eq!(step(&pr(7), since, &[run(7, 200, outcome)]), Step::Remove);
    }
}

#[test]
fn an_older_run_another_prs_or_one_that_took_nothing_does_not_count() {
    let since = Some(UnixTime::from_seconds(200));
    let runs = [
        run(7, 100, RunOutcome::Started),
        run(8, 200, RunOutcome::Started),
        run(7, 200, RunOutcome::Failed),
        run(7, 300, RunOutcome::Skipped),
    ];
    assert_eq!(step(&pr(7), since, &runs), Step::Fire);
}
