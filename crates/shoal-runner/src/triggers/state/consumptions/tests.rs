use super::*;

pub(super) fn taken() -> Vec<StoredTaken> {
    vec![StoredTaken {
        taken_at: UnixTime::from_seconds(1_700_000_000),
    }]
}

#[test]
fn a_run_takes_the_request_when_it_starts_or_finds_one_that_did() {
    let taking = [
        RunOutcome::Started,
        RunOutcome::Continued,
        RunOutcome::Queued,
        RunOutcome::Duplicate,
    ];
    for outcome in taking {
        assert!(took_request(outcome), "{outcome:?}");
    }
    for outcome in [RunOutcome::Skipped, RunOutcome::Failed] {
        assert!(!took_request(outcome), "{outcome:?}");
    }
}
