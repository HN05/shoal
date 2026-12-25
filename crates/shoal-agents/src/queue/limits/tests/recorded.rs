//! One run is matched step by step against the whole runs before it, while the
//! next run of its key waits beside it on a machine where both fit only one at
//! a time at the 95th percentile of their peaks.
use shoal_curves::{Cpu, Curve, Forecast, Programs, READ_STEP, Reading, Step, waiting_profile};
use shoal_daemon_base::run_usage::recorded::{Fixture, FixtureRun};

use super::*;
use crate::queue::state::{PauseState, RunningMeasured};

const EARLIER: usize = 20;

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

fn peaks_covered(earlier: &[&FixtureRun]) -> u64 {
    let mut peaks: Vec<u64> = earlier.iter().map(|run| run.peak_memory).collect();
    peaks.sort_unstable();
    peaks[(peaks.len() * 95).div_ceil(100) - 1]
}

fn running(counted: u64, using: u64, rest: Option<shoal_curves::Profile>) -> RunningMeasured {
    RunningMeasured {
        id: "running".into(),
        repository: "repo".into(),
        space: None,
        running_for: Duration::ZERO,
        active: Duration::ZERO,
        runs_for: None,
        using,
        expected: counted,
        margin: 0,
        swapped: 0,
        cached: 0,
        pause: PauseState::Running,
        backfilled: false,
        by_hand: false,
        interruptions: Default::default(),
        rest,
    }
}

struct Replayed<'a> {
    run: &'a FixtureRun,
    earlier: Vec<Curve>,
    counted: u64,
}

impl Replayed<'_> {
    fn starts_beside(&self, work: u64, curves: bool) -> Option<usize> {
        let mut forecast = Forecast::new(&self.earlier, None, Default::default());
        let profile = waiting_profile(&self.earlier).filter(|_| curves);
        let steps = self.run.curve.steps().iter().enumerate();
        for (index, step) in steps.filter_map(|(index, step)| Some((index, step.as_ref()?))) {
            forecast.record(reading(index, step));
            let rest = forecast.rest().map(|rest| rest.memory(1, 0));
            let run = running(self.counted, step.memory, rest.filter(|_| curves));
            let left = work.saturating_sub(self.counted.max(step.memory));
            let limits = Limits {
                budget: Some(capacity::Budget {
                    free: left,
                    deficit: 0,
                    unestimated: 2 * GIB,
                    builds_only: 0,
                }),
                relief: run.relief(),
                profiles: profile
                    .iter()
                    .map(|profile| ("next".into(), profile.clone()))
                    .collect(),
                ..dynamic(free(left))
            };
            let next = command("next", self.counted);
            if !admit(&[], &[next], &limits, false).is_empty() {
                return Some(index);
            }
        }
        None
    }

    fn peak_step(&self) -> usize {
        let memory =
            |(_, step): &(usize, &Option<Step>)| step.as_ref().map_or(0, |step| step.memory);
        let steps = self.run.curve.steps().iter().enumerate();
        steps.max_by_key(memory).map_or(0, |(index, _)| index)
    }
}

fn replayed(fixture: &Fixture) -> Vec<Replayed<'_>> {
    let whole: Vec<&FixtureRun> = (fixture.runs.iter())
        .filter(|run| run.whole && !run.oom_killed)
        .collect();
    (EARLIER / 2..whole.len())
        .map(|at| {
            let earlier = &whole[at.saturating_sub(EARLIER)..at];
            Replayed {
                run: whole[at],
                earlier: earlier.iter().rev().map(|run| run.curve.clone()).collect(),
                counted: peaks_covered(earlier),
            }
        })
        .collect()
}

#[test]
fn a_build_starts_in_a_recorded_builds_test_tail_where_their_peaks_admit_none() {
    let fixture = Fixture::test_runs();
    let replayed = replayed(&fixture);
    let mut in_tail = 0;
    for run in &replayed {
        let work = run.counted * 3 / 2;
        assert_eq!(run.starts_beside(work, false), None);
        let started = run.starts_beside(work, true);
        in_tail += usize::from(started.is_some_and(|step| step > run.peak_step()));
    }
    assert!(
        in_tail * 10 >= replayed.len(),
        "{in_tail} of {} runs let the next start in their test tail",
        replayed.len()
    );
}
