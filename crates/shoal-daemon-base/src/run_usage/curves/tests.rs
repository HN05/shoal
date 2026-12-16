//! The recorded runs of a key replayed as each ran: matched step by step
//! against the whole runs before it, and counted at what that predicts,
//! within the estimate those runs set.
use std::{path::Path, time::Duration};

use serde::Deserialize;
use shoal_curves::{Cpu, Forecast, Programs, READ_STEP, Reading, Step};
use shoal_protocol::runs::CommandKey;

use super::*;
use crate::run_usage::{RunUsage, expected_memory, record_run};
use crate::time::UnixTime;

/// A key's runs as `scripts/run_curves.py` writes them, the earliest first.
#[derive(Deserialize)]
struct Fixture {
    runs: Vec<RecordedRun>,
}

#[derive(Deserialize)]
struct RecordedRun {
    ended_at: UnixTime,
    whole: bool,
    oom_killed: bool,
    peak_memory: u64,
    duration: u64,
    curve: Curve,
}

impl RecordedRun {
    fn usage(&self) -> RunUsage {
        RunUsage {
            ended_at: self.ended_at,
            peak_memory: self.peak_memory,
            duration: Duration::from_secs(self.duration),
            whole: self.whole,
            oom_killed: self.oom_killed,
            estimate: None,
            pauses: Vec::new(),
            stop: None,
            curve: self.curve.clone(),
        }
    }
}

/// What one run's replay predicted at each step it predicted: the cost
/// per unit, what that counts the run at, and the most the run used per
/// unit from that step on.
struct Replayed {
    estimate: Estimate,
    /// Its highest cost per unit.
    peak: u64,
    steps: Vec<ReplayedStep>,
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
fn replay_run(mut forecast: Forecast, estimate: Estimate, run: &RecordedRun) -> Replayed {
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
    };
    for (at, (index, step)) in steps.iter().enumerate() {
        forecast.record(reading(*index, step));
        let Some(prediction) = forecast.prediction() else {
            continue;
        };
        let rest = steps[at..].iter().map(|(_, step)| per_unit(step)).max();
        replayed.steps.push(ReplayedStep {
            per_unit: prediction.per_unit,
            counted: predicted_memory(&estimate, &prediction),
            rest: rest.unwrap_or(0),
        });
    }
    replayed
}

/// Each whole run of `fixture`, recorded one by one, replayed against
/// those recorded before it.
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
        let estimate = expected_memory(&state, &repository, &key);
        let forecast = Forecast::new(&earlier_curves(&state, &repository, &key));
        if let (Some(estimate), Some(forecast)) = (estimate, forecast) {
            replayed.push(replay_run(forecast, estimate, run));
        }
        record_run(db, &repository, &key, &run.usage());
    }
    replayed
}

fn test_runs() -> Vec<Replayed> {
    let fixture = include_str!("../../../tests/fixtures/test_curves.json");
    replay(&serde_json::from_str(fixture).expect("a fixture of run_curves.py"))
}

#[test]
fn recorded_runs_are_counted_below_their_estimate_only_where_they_need_less() {
    let replayed = test_runs();
    let predicted: usize = replayed.iter().map(|run| run.steps.len()).sum();
    assert!(predicted >= 300, "{predicted} steps predicted");
    for run in &replayed {
        for step in run.steps.iter().filter(|step| step.counted < step.rest) {
            assert!(
                run.estimate.memory < step.rest,
                "counted at {} below the {} its rest needed, which its estimate {} covered",
                step.counted,
                step.rest,
                run.estimate.memory
            );
        }
    }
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
