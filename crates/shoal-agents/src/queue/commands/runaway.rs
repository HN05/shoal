//! The runs of devmini's `test-affected` from 21 to 25 December 2026, each
//! admitted and recorded as the daemon admits and records a command. One
//! request of it ran a test that grew without bound, to 186 GiB on a
//! machine of 16 GiB, across five runs its wrapper reran after each stop.
use std::{collections::HashMap, time::Duration};

use serde::Deserialize;
use shoal_curves::{Cpu, Curve, Forecast, Programs, Reading, Recording};
use shoal_daemon_base::run_usage::{
    RunKey, RunStop, RunUsage, earlier_curves, predicted, predictions_miss_by, record_run,
};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId};
use shoal_protocol::{
    runs::{AdmitAs, CommandKey, Estimate},
    time::UnixTime,
};

use super::{admitted_estimate, request_of};
use crate::queue::concurrency::PerJob;

const GIB: u64 = 1 << 30;

/// The memory of the machine the runs ran on.
const MACHINE: u64 = 16 * GIB;

/// Cores only spread an estimate without a cost per job, which still
/// counts at no less than that estimate.
const CORES: u32 = 8;

/// A run as the fixture keeps it, as the store keeps its runs.
#[derive(Deserialize)]
struct Kept {
    ended_at: UnixTime,
    peak_memory: u64,
    duration: Option<u64>,
    whole: bool,
    oom_killed: bool,
    estimate: Option<u64>,
    pauses: Vec<u64>,
    stop: Option<RunStop>,
    curve: Curve,
    after_stop: bool,
    failed: bool,
    shortfall: Option<u64>,
    request: Option<ExecutionId>,
}

fn database() -> rusqlite::Connection {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let repository =
        shoal_protocol::test_support::repository("repo", std::path::Path::new("/repo"));
    shoal_store::test_support::seeded(&mut db, |tx| {
        shoal_store::test_support::seeds::repository(tx, &repository)
    })
    .unwrap();
    db
}

fn test_affected() -> CommandKey {
    CommandKey::Named("test-affected".into())
}

/// A key of the same repository whose runs are ordinary.
fn build() -> CommandKey {
    CommandKey::Named("build".into())
}

/// A recorded run with the request it ran for: the runaway request's runs
/// are its, and each other run is a request of its own.
struct Run {
    request: ExecutionId,
    usage: RunUsage,
}

/// The recorded runs of `test-affected`, the earliest first.
fn recorded() -> Vec<Run> {
    let kept: Vec<Kept> = serde_json::from_str(include_str!("runaway/test_affected.json")).unwrap();
    (kept.into_iter().enumerate())
        .map(|(at, kept)| Run {
            request: kept.request.unwrap_or_else(|| format!("run {at}").into()),
            usage: RunUsage {
                ended_at: kept.ended_at,
                peak_memory: kept.peak_memory,
                duration: Duration::from_secs(kept.duration.unwrap_or(0)),
                whole: kept.whole,
                oom_killed: kept.oom_killed,
                estimate: kept.estimate,
                pauses: kept.pauses.into_iter().map(Duration::from_secs).collect(),
                stop: kept.stop,
                curve: kept.curve,
                after_stop: kept.after_stop,
                failed: kept.failed,
                shortfall: kept.shortfall,
                request: None,
            },
        })
        .collect()
}

fn the_runaway() -> ExecutionId {
    "runaway".into()
}

/// Synthetic, not recorded: thirty whole runs of [`build`] at four jobs,
/// of 2 to 2.5 GiB, ending a minute apart before `until`.
fn ordinary_builds(until: UnixTime) -> Vec<(CommandKey, Run)> {
    (0..30)
        .map(|at: u64| {
            let peak = 2 * GIB + (at % 3) * GIB / 4;
            let mut recording = Recording::new(shoal_curves::READ_STEP);
            recording.record(Reading {
                at: shoal_curves::READ_STEP,
                memory: peak,
                cpu: None,
                concurrency: Some(4),
                programs: Programs::new(),
                fifo: shoal_curves::FifoUse::Unknown,
            });
            let ended_at = UnixTime::from_seconds(until.seconds() - 60 * (30 - at as i64));
            let usage = RunUsage {
                ended_at,
                peak_memory: peak,
                duration: Duration::from_secs(60),
                whole: true,
                oom_killed: false,
                estimate: None,
                pauses: Vec::new(),
                stop: None,
                curve: recording.curve(),
                after_stop: false,
                failed: false,
                shortfall: None,
                request: None,
            };
            let request = format!("build {at}").into();
            (build(), Run { request, usage })
        })
        .collect()
}

/// The recorded runs as `test-affected`'s, after the ordinary runs of
/// [`build`] where `with_build`.
fn history(runs: Vec<Run>, with_build: bool) -> Vec<(CommandKey, Run)> {
    let builds = match with_build {
        true => ordinary_builds(runs[0].usage.ended_at),
        false => Vec::new(),
    };
    let runs = runs.into_iter().map(|run| (test_affected(), run));
    builds.into_iter().chain(runs).collect()
}

/// What admission counted a run of `test-affected` at.
#[derive(Debug, Clone, Copy)]
struct Counted {
    peak: u64,
    /// Whether it reran an earlier run's request.
    rerun: bool,
    estimate: Option<u64>,
    /// At one job as it starts.
    at_start: Option<u64>,
    /// What its key's predictions miss by.
    missed_by: Option<u64>,
    /// The most its prediction counted it at while it ran, under a
    /// jobserver or not.
    predicted: Option<u64>,
}

/// The most admission counts `run`, admitted at `estimate` and
/// `per_job`, at as `forecast` follows it step by step, with its shortfall.
fn follow(
    mut forecast: Forecast,
    (estimate, per_job): (&Estimate, &PerJob),
    run: &RunUsage,
) -> (Option<u64>, Option<u64>) {
    let mut most = None::<u64>;
    let step = run.curve.step();
    for (index, at) in run.curve.steps().iter().enumerate() {
        let Some(at) = at else { continue };
        forecast.record(Reading {
            at: step * u32::try_from(index).unwrap(),
            memory: at.memory,
            cpu: (at.millicores).map(|millicores| Cpu::Cores(f64::from(millicores) / 1000.0)),
            concurrency: at.concurrency,
            programs: Programs::new(),
            fifo: at.fifo,
        });
        if let Some(prediction) = forecast.prediction() {
            let jobs = at.concurrency.unwrap_or(1).max(1);
            let controlled = per_job.predicted(&prediction).expected(jobs, 0, 0);
            let uncontrolled = predicted(estimate, &prediction).memory;
            let counted = controlled.max(uncontrolled);
            most = Some(most.map_or(counted, |most| most.max(counted)));
        }
    }
    (most, forecast.shortfall())
}

/// How each request's next run is admitted: as it reruns after its run
/// before it stopped, as its wrapper asks.
#[derive(Default)]
struct Wrappers(HashMap<ExecutionId, (AdmitAs, ExecutionId)>);

impl Wrappers {
    /// How `request`'s next run is admitted and its execution: a new
    /// request's first run is the request's execution.
    fn next(&mut self, request: &ExecutionId) -> (AdmitAs, ExecutionId) {
        let next = match self.0.get(request) {
            None => (AdmitAs::New, request.clone()),
            Some((admit_as, before)) => {
                let execution = format!("{before} again").into();
                (admit_as.rerun_after(Some(before.clone())), execution)
            }
        };
        self.0.insert(request.clone(), next.clone());
        next
    }
}

/// `runs` admitted and recorded one by one as the daemon admits and records
/// a command, each with the shortfall its prediction gives against those
/// before it, with what admission counted each run of `test-affected` at.
fn replay(runs: &[(CommandKey, Run)]) -> Vec<Counted> {
    let mut db = database();
    let repository = RepositoryId::from("repo");
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let mut wrappers = Wrappers::default();
    let mut counted = Vec::new();
    for (command, run) in runs {
        let state = tx.state();
        let key = RunKey::Command(command.clone());
        let (admit_as, execution) = wrappers.next(&run.request);
        let (estimate, jobs) = admitted_estimate(&state, &repository, (command, &admit_as));
        let per_job = estimate.map(|estimate| PerJob::of(&estimate, jobs, CORES));
        let missed_by = predictions_miss_by(&state, &repository, &key);
        let forecast = Forecast::new(&earlier_curves(&state, &repository, &key), missed_by);
        let (most, shortfall) = match (forecast, &estimate, &per_job) {
            (Some(forecast), Some(estimate), Some(per_job)) => {
                follow(forecast, (estimate, per_job), &run.usage)
            }
            _ => (None, None),
        };
        if *command == test_affected() {
            counted.push(Counted {
                peak: run.usage.peak_memory,
                rerun: admit_as.first_run().is_some(),
                estimate: estimate.map(|estimate| estimate.memory),
                at_start: per_job.map(|per_job| per_job.expected(1, 0, 0)),
                missed_by,
                predicted: most,
            });
        }
        let usage = RunUsage {
            shortfall,
            request: request_of(&admit_as, Some(execution)),
            ..run.usage.clone()
        };
        assert_eq!(usage.request.as_ref(), Some(&run.request));
        record_run(tx, &repository, &key, &usage);
    }
    counted
}

/// The places in the recorded runs of the runaway request's runs.
fn runaway(runs: &[Run]) -> Vec<usize> {
    (runs.iter().enumerate())
        .filter(|(_, run)| run.request == the_runaway())
        .map(|(at, _)| at)
        .collect()
}

/// The runs of `requests - 1` independent requests before the runaway
/// one, its runs, then the four requests after it.
fn short(runs: Vec<Run>, requests: usize) -> Vec<Run> {
    let chain = runaway(&runs);
    let (first, after) = (chain[0], chain[chain.len() - 1] + 1);
    let keep = |at: usize| {
        (first + 1 - requests..first).contains(&at)
            || chain.contains(&at)
            || (after..after + 4).contains(&at)
    };
    (runs.into_iter().enumerate())
        .filter(|(at, _)| keep(*at))
        .map(|(_, run)| run)
        .collect()
}

/// The runs of `counted` of requests after the runaway one began.
fn after_runaway(runs: &[Run], counted: &[Counted]) -> Vec<Counted> {
    let first = runaway(runs)[0];
    (counted.iter().skip(first + 1))
        .filter(|run| !run.rerun)
        .copied()
        .collect()
}

/// Whether `bytes`, where known, leave room on the machine beside it.
fn fits(bytes: Option<u64>) -> bool {
    bytes.is_none_or(|bytes| bytes < MACHINE)
}

#[test]
fn no_later_request_counts_at_the_runaway_one_s_size() {
    let runs = recorded();
    let counted = replay(&history(recorded(), false));

    let later = after_runaway(&runs, &counted);

    assert!(later.len() > 60, "{} later requests", later.len());
    for run in later {
        assert!(fits(run.estimate), "{run:?}");
        assert!(fits(run.at_start), "{run:?}");
        assert!(fits(run.missed_by), "{run:?}");
        assert!(fits(run.predicted), "{run:?}");
    }
}

#[test]
fn the_runaway_request_s_reruns_keep_its_peak_as_their_floor() {
    let runs = recorded();
    let counted = replay(&history(recorded(), false));
    let chain = runaway(&runs);

    // Its second stop, at 09:25, left its next rerun, at 09:36, no less
    // than that stop's peak.
    let (stopped, rerun) = (&counted[chain[1]], &counted[chain[2]]);

    assert!(rerun.rerun);
    assert!(rerun.estimate >= Some(stopped.peak), "{rerun:?}");
    assert!(rerun.at_start >= Some(stopped.peak), "{rerun:?}");
}

#[test]
fn a_short_history_beside_an_ordinary_key_counts_later_requests_by_the_repository() {
    for requests in [5, 10, 19] {
        let kept = short(recorded(), requests);
        let counted = replay(&history(short(recorded(), requests), true));

        for run in after_runaway(&kept, &counted) {
            assert!(fits(run.estimate), "{requests} requests: {run:?}");
            assert!(fits(run.at_start), "{requests} requests: {run:?}");
        }
    }
}

/// A limit, which learning from each run's own curve (#6441) is to lift: a
/// repository whose errors are too few in all still lets one runaway
/// request set the margins of the requests after it.
#[test]
fn a_repository_of_too_few_errors_still_counts_later_requests_at_the_runaway() {
    let kept = short(recorded(), 5);
    let counted = replay(&history(short(recorded(), 5), false));

    let next = after_runaway(&kept, &counted)[0];

    assert!(!fits(next.estimate), "{next:?}");
    assert!(!fits(next.at_start), "{next:?}");
}
