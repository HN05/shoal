use shoal_curves::{
    Cpu, Curve, Earlier, FifoUse, Follower, Forecast, Learned, Programs, READ_STEP, Reading,
    Recording, Relation,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::CommandKey;

use super::super::{Measured, MeasuredKind};
use super::*;

/// The steps of a build that uses 4 cores.
fn reading(step: u32) -> Reading {
    Reading {
        at: READ_STEP * step,
        memory: 1 << 30,
        cpu: Some(Cpu::Cores(4.0)),
        concurrency: None,
        programs: Programs::new(),
        fifo: FifoUse::Unknown,
    }
}

fn curve() -> Curve {
    let mut recording = Recording::new(READ_STEP);
    (1..=24).for_each(|step| recording.record(reading(step)));
    recording.curve()
}

/// A forecast from `earlier` that followed a run through a minute.
fn followed(earlier: &[Curve]) -> Forecast {
    let runs: Vec<Earlier<'_>> = (earlier.iter())
        .map(|curve| Earlier {
            curve,
            peak: 1 << 30,
            active: READ_STEP * 24,
            paused: Duration::ZERO,
            whole: true,
            relation: Relation::Same,
        })
        .collect();
    let mut forecast = Forecast::new(earlier, None, Follower::new(&runs, &Learned::default()));
    (1..=12).for_each(|step| forecast.record(reading(step)));
    forecast
}

fn admitted(queue: &AgentQueue) -> OneShotAdmission<'_> {
    let repository: RepositoryId = "repo".into();
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: None,
        per_job: None,
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    admission.admit_now();
    admission
}

#[test]
fn a_command_overlaps_with_the_user_time_it_reported() {
    let queue = AgentQueue::default();
    let admission = admitted(&queue);
    let run = || queue.overlapping().into_values().next().unwrap();
    assert_eq!(run(), Run::default(), "it has yet to report");

    let seconds = Duration::from_secs;
    admission.spent(Some(seconds(5)), Some(seconds(4)));
    let spent = run().spent.unwrap();
    assert_eq!((spent.total, spent.user), (seconds(5), seconds(4)));

    admission.spent(Some(seconds(6)), None);
    assert_eq!(run().spent, None, "a tree's sum tells no user time");
}

#[test]
fn only_earlier_runs_foretell_the_cores_a_command_uses() {
    let queue = AgentQueue::default();
    let admission = admitted(&queue);
    let expected = || queue.overlapping().into_values().next().unwrap().expected;

    admission.forecasts_with(followed(&[curve(), curve(), curve()]));
    let cores = expected().expect("the runs before it foretell it");
    assert!((3.5..=4.5).contains(&cores), "{cores}");

    admission.forecasts_with(followed(&[]));
    assert_eq!(expected(), None, "swap may have slowed its own readings");
}

#[test]
fn a_resumed_command_reports_anew_before_its_pace_counts() {
    let queue = AgentQueue::default();
    let admission = admitted(&queue);
    admission.pauses_with(|_| {});
    let second = Some(Duration::from_secs(1));
    admission.spent(second, second);
    let id = queue.overlapping().into_keys().next().unwrap();

    assert!(queue.pause_measured(&id, "higher-ranked work"));
    assert_eq!(queue.overlapping(), Runs::new());
    assert_eq!(queue.start_oneshot(&id), Some(true));
    assert_eq!(queue.overlapping()[&id].spent, None);
}
