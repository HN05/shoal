//! Recorded runs of one key replayed through admission: one runs, matched
//! step by step against the whole runs before it, while the next run of
//! its key waits beside it on a machine where both fit only one at a time
//! at the 95th percentile of their peaks.
use shoal_curves::{Cpu, Curve, Forecast, Programs, READ_STEP, Reading, Step, waiting_profile};
use shoal_daemon_base::run_usage::recorded::{Fixture, FixtureRun};

use super::*;
use crate::queue::state::{PauseState, RunningMeasured};

/// How many of a key's latest whole runs its prediction reads.
const EARLIER: usize = 20;

/// How long a run runs before its curve tells an incremental seed build
/// from a full one.
const MATCHED: Duration = Duration::from_secs(60);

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

/// What the 95th percentile of the `earlier` runs' peaks reach.
fn peaks_covered(earlier: &[&FixtureRun]) -> u64 {
    let mut peaks: Vec<u64> = earlier.iter().map(|run| run.peak_memory).collect();
    peaks.sort_unstable();
    peaks[(peaks.len() * 95).div_ceil(100) - 1]
}

/// The running run that holds `using`, counted at `counted`, with what
/// its curve so far predicts it holds in each step from now, if anything.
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

/// A recorded run of a key and the whole runs of its key before it.
struct Replayed<'a> {
    run: &'a FixtureRun,
    earlier: Vec<Curve>,
    /// What the 95th percentile of the earlier runs' peaks reach, which
    /// both the running run and the waiting one count at.
    counted: u64,
}

impl Replayed<'_> {
    /// The first step of the run at which admission starts the next run
    /// of its key beside it on a machine whose work may use `work` bytes,
    /// by the predicted curves where `curves`, else at their peaks.
    fn starts_beside(&self, work: u64, curves: bool) -> Option<usize> {
        let mut forecast = Forecast::new(&self.earlier, [])?;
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
                    agent: 2 * GIB,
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

    /// The most admission counts the run at in any step ahead, once its
    /// first `ran` steps are recorded.
    fn counted_after(&self, ran: usize) -> Option<u64> {
        let mut forecast = Forecast::new(&self.earlier, [])?;
        let mut using = 0;
        for (index, step) in self.run.curve.steps().iter().enumerate().take(ran) {
            let Some(step) = step else { continue };
            forecast.record(reading(index, step));
            using = step.memory;
        }
        let rest = forecast.rest()?.memory(1, 0);
        Some(running(self.counted, using, Some(rest)).usage().highest())
    }

    /// The step at which the run reached its peak.
    fn peak_step(&self) -> usize {
        let memory =
            |(_, step): &(usize, &Option<Step>)| step.as_ref().map_or(0, |step| step.memory);
        let steps = self.run.curve.steps().iter().enumerate();
        steps.max_by_key(memory).map_or(0, |(index, _)| index)
    }
}

/// Each whole run of `fixture` after the first few, with the whole runs
/// before it.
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

#[test]
fn a_recorded_incremental_seed_build_counts_at_its_own_size_once_it_runs() {
    let fixture = Fixture::seed_builds();
    let replayed = replayed(&fixture);
    let incremental: Vec<&Replayed> = (replayed.iter())
        .filter(|run| run.run.peak_memory * 2 <= run.counted)
        .collect();
    assert!(
        !incremental.is_empty(),
        "no incremental run among {}",
        replayed.len()
    );
    let own_size = (incremental.iter())
        .filter(|run| {
            let ran = usize::try_from(MATCHED.as_secs() / run.run.curve.step().as_secs()).unwrap();
            run.counted_after(ran)
                .is_some_and(|counted| counted <= run.run.peak_memory * 3 / 2)
        })
        .count();
    assert!(
        own_size * 2 >= incremental.len(),
        "{own_size} of {} incremental runs count at their own size",
        incremental.len()
    );
}
