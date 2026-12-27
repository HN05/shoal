//! The CPU time that running commands and seed builds spent, by which the
//! overload monitor judges whether sharing memory through swap helps them.
use std::time::{Duration, Instant};

use shoal_curves::Outlook;
use shoal_schedule::overlap::{Run, Runs, Spent};

use super::{AgentQueue, OneShot, OneShotAdmission, OneShotWork, oneshot_id};

impl AgentQueue {
    /// The commands and seed builds that run now, without the paused ones.
    pub(crate) fn overlapping(&self) -> Runs {
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter(|(_, run)| matches!(run.work, OneShotWork::Measured(_)))
            .filter(|(_, run)| run.admitted.borrow().is_some() && !run.pause_state.paused())
            .map(|(number, run)| {
                let overlapping = Run {
                    spent: run.spent,
                    expected: run.expected_cores(),
                };
                (oneshot_id(*number), overlapping)
            })
            .collect()
    }
}

impl OneShot {
    /// The cores it is expected to use over the next step, none where that
    /// rests on its own readings rather than on earlier runs.
    fn expected_cores(&self) -> Option<f64> {
        let Outlook::Expected(expected) = self.forecast.as_ref()?.outlook() else {
            return None;
        };
        let evidence = expected.evidence();
        if evidence.relation.is_none() || evidence.unlike >= 0.5 {
            return None;
        }
        let jobs = self.controlled().map_or(1, |held| held.jobs());
        let millicores = expected.demand(jobs).millicores?.likely.at(0);
        Some(millicores as f64 / 1000.0)
    }
}

impl OneShotAdmission<'_> {
    /// Record the CPU time the run has spent in all and in user mode, none
    /// where its report leaves either out.
    pub(crate) fn spent(&self, total: Option<Duration>, user: Option<Duration>) {
        let mut oneshots = self.queue.oneshots.lock().unwrap();
        if let Some(run) = oneshots.runs.get_mut(&self.number) {
            run.spent = total.zip(user).map(|(total, user)| Spent {
                at: Instant::now(),
                user,
                total,
            });
        }
    }
}

#[cfg(test)]
mod tests;
