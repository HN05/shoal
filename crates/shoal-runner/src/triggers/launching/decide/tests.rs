use shoal_protocol::triggers::RunOrigin;

use super::*;

const OUTCOMES: [RunOutcome; 7] = [
    RunOutcome::Started,
    RunOutcome::Continued,
    RunOutcome::Queued,
    RunOutcome::Launching,
    RunOutcome::Skipped,
    RunOutcome::Duplicate,
    RunOutcome::Failed,
];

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

fn expiry() -> UnixTime {
    UnixTime::from_seconds(600)
}

/// What a run with `outcome` and a space keeps of the key `k1` and the
/// subject `pr-7`.
fn kept_by(outcome: RunOutcome) -> Kept {
    let key = (Some("k1".to_owned()), expiry());
    kept(&run(outcome, Some("s1")), key, Some("pr-7".to_owned()))
}

#[test]
fn a_run_that_reached_a_space_keeps_its_key_and_only_a_start_its_subject() {
    let kept: Vec<(RunOutcome, Kept)> = OUTCOMES.map(|outcome| (outcome, kept_by(outcome))).into();
    let key = Some(("k1".to_owned(), expiry()));
    let subject = Some(("pr-7".to_owned(), SpaceId::from("s1")));
    let expected = OUTCOMES.map(|outcome| {
        let kept = match outcome {
            RunOutcome::Started => Kept {
                key: key.clone(),
                subject: subject.clone(),
            },
            RunOutcome::Continued => Kept {
                key: key.clone(),
                subject: None,
            },
            _ => Kept::default(),
        };
        (outcome, kept)
    });
    assert_eq!(kept, expected);
}

#[test]
fn a_launch_without_a_key_or_a_subject_keeps_neither() {
    let started = run(RunOutcome::Started, Some("s1"));
    assert_eq!(kept(&started, (None, expiry()), None), Kept::default());
}

#[test]
fn a_start_without_a_space_keeps_no_subject() {
    let started = run(RunOutcome::Started, None);
    let kept = kept(&started, (None, expiry()), Some("pr-7".to_owned()));
    assert_eq!(kept.subject, None);
}
