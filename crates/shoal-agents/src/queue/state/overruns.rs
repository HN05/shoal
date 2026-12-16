//! The running work as the overrun decision weighs it: each command's and
//! seed build's pause and stop, read live, and what the latest admission
//! pass found of the rest, which protection's thread cannot read itself.
//! `docs/design/protection.md` gives the rule under Overruns.
use std::time::Instant;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_schedule::overrun::{Ending, Run, Share};

use super::AgentQueue;
use crate::queue::target::swap_takes;
use crate::queue::timeline::Running;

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
    /// swap on disk has `pause_swap` bytes free for paused commands, none
    /// where a pause frees no memory.
    pub fn weighed(&self, now: Instant, pause_swap: u64) -> Weighed {
        let passed = self.passed.lock().unwrap().clone();
        let runs = (self.running_measured().into_iter())
            .filter_map(|run| {
                let hold = self.measured_hold(&run.id)?;
                let pauses = hold.pausable && swap_takes(hold.resident, pause_swap);
                let interruptions = run.interruptions;
                Some(Run {
                    ends_in: Running::command(&run).and_then(|running| running.ends_in),
                    active: run.active,
                    stop_frees: hold.resident,
                    pause_frees: pauses.then_some(hold.resident),
                    kept: Share::new(interruptions.kept_by_stop.unwrap_or(0.0)),
                    pause_risk: Share::new(interruptions.failed_by_pause.unwrap_or(0.0)),
                    id: run.id,
                })
            })
            .collect();
        Weighed {
            runs,
            jobs: aged(&passed, now),
            shedding: passed.shedding,
        }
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
