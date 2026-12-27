use super::*;
use crate::queue::state::{Measured, OneShotAdmission, Serving};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::{Estimate, EstimateSource, ExpectedDuration};

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn a_command_runs_long_past_three_times_and_five_minutes_beyond_its_expected_duration() {
    let cases = [
        (seconds(30), seconds(329), false),
        (seconds(30), seconds(330), true),
        (seconds(600), seconds(1799), false),
        (seconds(600), seconds(1800), true),
        (Duration::ZERO, seconds(299), false),
        (Duration::ZERO, seconds(300), true),
    ];

    for (expected, active, long) in cases {
        assert_eq!(
            runs_long(active, expected),
            long,
            "{active:?} against {expected:?}"
        );
    }
}

/// An admitted run of `kind`, serving the space `space` where it names one,
/// expected to take `expected`, which runs until its admission drops.
fn admitted<'a>(
    queue: &'a AgentQueue,
    kind: MeasuredKind,
    space: Option<&str>,
    expected: Option<Duration>,
) -> OneShotAdmission<'a> {
    let estimate = Estimate {
        memory: 1 << 30,
        source: EstimateSource::Own,
        margin: None,
        duration: expected.map(|expected| ExpectedDuration {
            seconds: expected.as_secs(),
            margin: 0,
            source: EstimateSource::Own,
            errors: EstimateSource::Own,
        }),
    };
    let measured = Measured {
        kind,
        estimate: Some(estimate),
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let serving = space.map(|space| Serving {
        space: space.into(),
        queued_after: 0,
    });
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, serving, measured, false, |_| {});
    admission.pauses_with(|_| {});
    admission.admit_now();
    admission
}

/// An admitted `shoal run test` of the space `space`, expected to take
/// `expected`.
fn admitted_command<'a>(
    queue: &'a AgentQueue,
    space: &str,
    expected: Option<Duration>,
) -> OneShotAdmission<'a> {
    let command = MeasuredKind::Command(CommandKey::Named("test".into()));
    admitted(queue, command, Some(space), expected)
}

#[test]
fn a_long_run_is_taken_once_and_one_without_an_expected_duration_never() {
    let queue = AgentQueue::default();
    let _timed = admitted_command(&queue, "timed", Some(seconds(30)));
    let _untimed = admitted_command(&queue, "untimed", None);
    let later = Instant::now() + seconds(3600);

    let taken = queue.take_long_runs(later);

    let spaces: Vec<_> = taken.iter().map(|run| run.space.clone()).collect();
    assert_eq!(spaces, [SpaceId::from("timed")], "{taken:?}");
    assert_eq!(queue.take_long_runs(later + seconds(60)), []);
}

#[test]
fn a_seed_build_a_command_of_no_space_and_a_paused_command_never_run_long() {
    let queue = AgentQueue::default();
    let command = || MeasuredKind::Command(CommandKey::Named("test".into()));
    let seed = MeasuredKind::SeedBuild {
        space: "task".into(),
        cache: "target".into(),
    };
    let _seed = admitted(&queue, seed, Some("seeded"), Some(seconds(30)));
    let _spaceless = admitted(&queue, command(), None, Some(seconds(30)));
    let paused = admitted_command(&queue, "paused", Some(seconds(30)));
    assert!(queue.pause_measured(&paused.id(), "higher-ranked work"));

    let taken = queue.take_long_runs(Instant::now() + seconds(3600));

    assert_eq!(taken, []);
}

#[test]
fn a_long_run_given_back_is_taken_again() {
    let queue = AgentQueue::default();
    let timed = admitted_command(&queue, "timed", Some(seconds(30)));
    let later = Instant::now() + seconds(3600);
    assert_eq!(queue.take_long_runs(later).len(), 1);

    queue.give_back_long_run(&timed.id());

    let again: Vec<_> = queue
        .take_long_runs(later)
        .into_iter()
        .map(|run| run.id)
        .collect();
    assert_eq!(again, [timed.id()]);
}
