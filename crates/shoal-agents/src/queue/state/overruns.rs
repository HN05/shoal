//! The running work as the overrun decision weighs it: each command's and
//! seed build's pause and stop, read live, and what the latest admission
//! pass found of the rest, which protection's thread cannot read itself.
//! `docs/design/protection.md` gives the rule under Overruns.
use std::time::{Duration, Instant};

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_schedule::overrun::{Ending, PAUSE_LIMIT, Run, Share};

use super::{AgentQueue, RunningMeasured};
use crate::capacity::Activity;
use crate::queue::target::{CommandHold, swap_takes};
use crate::queue::timeline::Running;
use crate::queued_starts::SWEEP_INTERVAL;

/// How long what an admission pass found stands. A dispatcher pass that
/// admits nothing skips admission, and protection must not ride an overrun
/// out on ends no pass refreshes.
const PASSED_LASTS: Duration = SWEEP_INTERVAL.saturating_mul(2);

/// What the latest admission pass found of the running work that is no
/// command or seed build.
#[derive(Debug, Clone, Default)]
pub struct Passed {
    /// When the pass read it.
    pub at: Option<Instant>,
    /// The CI jobs' predicted ends, from then.
    pub jobs: Vec<Ending>,
    /// Whether a build gave back jobserver tokens beyond its grant then.
    pub shedding: bool,
}

/// The running work as the overrun decision weighs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Weighed {
    pub runs: Vec<Run>,
    /// The CI jobs' predicted ends from now.
    pub jobs: Vec<Ending>,
    pub shedding: bool,
}

impl AgentQueue {
    /// Keep what an admission pass found of the running work that is no
    /// command or seed build.
    pub fn keep_passed(&self, passed: Passed) {
        *self.passed.lock().unwrap() = passed;
    }

    /// The running work as the overrun decision weighs it at `now`, where
    /// the machine has `pause_room` bytes of room for paused commands, none
    /// where a pause frees no memory.
    pub fn weighed(&self, now: Instant, pause_room: u64) -> Weighed {
        let passed = standing(self.passed.lock().unwrap().clone(), now);
        let runs = (self.running_measured().into_iter())
            .filter_map(|run| {
                let hold = self.measured_hold(&run.id)?;
                Some(weighed_run(run, hold, pause_room))
            })
            .collect();
        Weighed {
            runs,
            jobs: aged(&passed, now),
            shedding: passed.shedding,
        }
    }
}

/// `run`, which holds `hold`, as the overrun decision weighs it, where the
/// machine has `pause_room` bytes of room for paused commands. Its active page
/// cache outlasts it, so neither its stop nor its pause counts that.
fn weighed_run(run: RunningMeasured, hold: CommandHold, pause_room: u64) -> Run {
    let frees = hold.resident.saturating_sub(run.cached);
    let pauses = hold.pausable && swap_takes(hold.resident, pause_room);
    let interruptions = run.interruptions;
    Run {
        ends_in: Running::command(&run).and_then(|running| running.ends_in()),
        active: run.active,
        stop_frees: frees,
        pause_frees: pauses.then_some(frees),
        pause_limit: interruptions
            .pause_limit(PAUSE_LIMIT)
            .unwrap_or(PAUSE_LIMIT),
        kept: Share::new(interruptions.kept_by_stop.unwrap_or(0.0)),
        id: run.id,
    }
}

/// When the running CI job of `activity` is predicted to end, counted at
/// `unestimated` without an estimate, and the RAM its end frees: what it holds
/// beyond its swap and active page cache. A bid holds none yet, and a job
/// frees none where its memory, or how much of it outlasts the job, cannot
/// be read, as for a job outside a scope.
pub fn job_ending(activity: &Activity, unestimated: u64) -> Option<Ending> {
    let Activity::Job {
        memory: Some(using),
        outlasting: Some(outlasting),
        ..
    } = *activity
    else {
        return None;
    };
    let frees = using.saturating_sub(outlasting);
    let ends_in = Running::job(activity, unestimated)?.ends_in()?;
    (frees > 0).then_some(Ending { ends_in, frees })
}

/// `passed` while it stands at `now`, else nothing.
fn standing(passed: Passed, now: Instant) -> Passed {
    let stands = (passed.at).is_some_and(|at| now.saturating_duration_since(at) <= PASSED_LASTS);
    match stands {
        true => passed,
        false => Passed::default(),
    }
}

/// The CI jobs' ends `passed` predicted, as far as they are from `now`;
/// none of those it predicted ended since, which ran past their end.
fn aged(passed: &Passed, now: Instant) -> Vec<Ending> {
    let since = (passed.at).map_or(std::time::Duration::ZERO, |at| {
        now.saturating_duration_since(at)
    });
    (passed.jobs.iter())
        .filter_map(|job| {
            Some(Ending {
                ends_in: job.ends_in.checked_sub(since)?,
                frees: job.frees,
            })
        })
        .collect()
}

impl Weighed {
    /// The runs among `ids`, as candidates, and the predicted ends of the
    /// other running work.
    pub fn among(self, ids: &[QueueEntryId]) -> (Vec<Run>, Vec<Ending>) {
        let (runs, others): (Vec<Run>, Vec<Run>) =
            (self.runs.into_iter()).partition(|run| ids.contains(&run.id));
        let ended = others.into_iter().filter_map(|run| {
            Some(Ending {
                ends_in: run.ends_in?,
                frees: run.stop_frees,
            })
        });
        (runs, ended.chain(self.jobs).collect())
    }
}

#[cfg(test)]
mod tests;
