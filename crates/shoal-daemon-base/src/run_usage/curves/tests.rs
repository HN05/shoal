//! The recorded runs of a key replayed as each ran: matched step by step
//! against the whole runs before it, and counted at what that predicts,
//! within the estimate those runs set.
use std::path::Path;

use shoal_curves::{Cpu, Forecast, Programs, READ_STEP, Reading, Step};
use shoal_protocol::runs::CommandKey;

use super::*;
use crate::run_usage::recorded::{Fixture, FixtureRun};
use crate::run_usage::{expected_memory, record_run};

/// What one run's replay predicted at each step it predicted: the cost
/// per unit, what that counts the run at, and the most the run used per
/// unit from that step on; with how far it used more than predicted.
struct Replayed {
    estimate: Estimate,
    /// Its highest cost per unit.
    peak: u64,
    steps: Vec<ReplayedStep>,
    shortfall: Option<u64>,
}

struct ReplayedStep {
    per_unit: u64,
    counted: u64,
    rest: u64,
}

fn per_unit(step: &Step) -> u64 {
    step.memory / u64::from(step.concurrency.unwrap_or(1).max(1))
}

/// The reading the step `index` of a curve stands for.
fn reading(index: usize, step: &Step) -> Reading {
    let at = READ_STEP * u32::try_from(index).unwrap();
    let used = |millicores: u32| READ_STEP * millicores / 1000;
    Reading {
        at,
        memory: step.memory,
        cpu: (step.millicores).map(|millicores| Cpu::Counted {
            used: used(millicores),
            over: READ_STEP,
        }),
        concurrency: step.concurrency,
        programs: Programs::new(),
        fifo: step.fifo,
    }
}

/// `run`'s curve read step by step through `forecast`, counted within
/// `estimate`.
fn replay_run(mut forecast: Forecast, estimate: Estimate, run: &FixtureRun) -> Replayed {
    let steps: Vec<(usize, &Step)> = (run.curve.steps().iter().enumerate())
        .filter_map(|(index, step)| Some((index, step.as_ref()?)))
        .collect();
    let mut replayed = Replayed {
        estimate,
        peak: steps
            .iter()
            .map(|(_, step)| per_unit(step))
            .max()
            .unwrap_or(0),
        steps: Vec::new(),
        shortfall: None,
    };
    for (at, (index, step)) in steps.iter().enumerate() {
        forecast.record(reading(*index, step));
        let Some(prediction) = forecast.prediction() else {
            continue;
        };
        let rest = steps[at..].iter().map(|(_, step)| per_unit(step)).max();
        replayed.steps.push(ReplayedStep {
            per_unit: prediction.per_unit,
            counted: predicted(&estimate, &prediction).memory,
            rest: rest.unwrap_or(0),
        });
    }
    replayed.shortfall = forecast.shortfall();
    replayed
}

/// Each whole run of `fixture`, recorded one by one with its shortfall,
/// replayed against those recorded before it.
fn replay(fixture: &Fixture) -> Vec<Replayed> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let repository = shoal_protocol::test_support::repository("repo", Path::new("/repo"));
    shoal_store::test_support::seeded(&mut db, |tx| {
        shoal_store::test_support::seeds::repository(tx, &repository)
    })
    .unwrap();
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (repository, key) = (
        repository.id,
        RunKey::Command(CommandKey::Named("test".into())),
    );
    let mut replayed = Vec::new();
    for run in fixture
        .runs
        .iter()
        .filter(|run| run.whole && !run.oom_killed)
    {
        let state = db.state();
        let estimate = expected_memory(&state, &repository, &key, None);
        let forecast = Forecast::new(
            &earlier_curves(&state, &repository, &key),
            predictions_miss_by(&state, &repository, &key),
        );
        let mut usage = run.usage();
        if let (Some(estimate), Some(forecast)) = (estimate, forecast) {
            let run = replay_run(forecast, estimate, run);
            usage.shortfall = run.shortfall;
            replayed.push(run);
        }
        record_run(db, &repository, &key, &usage);
    }
    replayed
}

fn test_runs() -> Vec<Replayed> {
    replay(&Fixture::test_runs())
}

/// A prediction's margin covers most of its key's misses, not the
/// largest, so about one predicted run in ten may count below what the
/// rest of it needs where its estimate would have covered that.
#[test]
fn recorded_runs_are_counted_below_their_estimate_and_their_need_about_one_in_ten() {
    let replayed = test_runs();
    let predicted: usize = replayed.iter().map(|run| run.steps.len()).sum();
    assert!(predicted >= 300, "{predicted} steps predicted");
    let runs: Vec<&Replayed> = replayed
        .iter()
        .filter(|run| !run.steps.is_empty())
        .collect();
    let short = (runs.iter())
        .filter(|run| {
            (run.steps.iter())
                .any(|step| step.counted < step.rest && step.rest <= run.estimate.memory)
        })
        .count();
    let allowed = (runs.len() as f64 * (1.0 - crate::run_usage::calibration::COVERED)).ceil();
    assert!(
        short as f64 <= allowed,
        "{short} of {} runs short",
        runs.len()
    );
}

#[test]
fn recorded_runs_are_predicted_less_once_their_heavy_part_is_over() {
    let replayed = test_runs();
    let long: Vec<&Replayed> = (replayed.iter())
        .filter(|run| run.steps.len() >= 10)
        .collect();
    let change = |run: &Replayed| {
        let (first, last) = (run.steps[0].per_unit, run.steps.last().unwrap().per_unit);
        last.cmp(&first)
    };
    let fell = long.iter().filter(|run| change(run).is_lt()).count();
    let rose = long.iter().filter(|run| change(run).is_gt()).count();
    assert!(
        fell * 2 > long.len() && rose < fell,
        "of {} runs {fell} fell and {rose} rose",
        long.len()
    );
}

#[test]
fn recorded_runs_smaller_than_their_estimate_are_predicted_near_their_need() {
    let replayed = test_runs();
    let small =
        (replayed.iter()).filter(|run| !run.steps.is_empty() && run.peak < run.estimate.central());
    for run in small {
        let first = run.steps[0].per_unit;
        assert!(
            first <= 2 * run.peak,
            "first predicted {first}, its peak {}, its estimate {}",
            run.peak,
            run.estimate.memory
        );
    }
}

#[test]
fn recorded_runs_count_below_two_thirds_of_their_estimates_once_their_key_misses_are_known() {
    let replayed = test_runs();
    let steps = || {
        replayed
            .iter()
            .flat_map(|run| run.steps.iter().map(move |step| (run, step)))
    };
    let counted: u64 = steps().map(|(_, step)| step.counted).sum();
    let estimated: u64 = steps().map(|(run, _)| run.estimate.memory).sum();
    assert!(
        counted * 3 < estimated * 2,
        "counted at {counted} of the estimates' {estimated}"
    );
}
