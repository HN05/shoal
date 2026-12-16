use shoal_protocol::runs::Estimate;

use super::{
    RunKey, RunUsage, active,
    calibration::{Measure, Ran},
    estimates::{self, Observed, Runs, Scope},
};

/// The runs of one repository held in memory, the earliest first, which a
/// replay extends with the runs it simulates. Its estimates are those the
/// same runs in the store give.
#[derive(Debug, Clone, Default)]
pub struct RunHistory(Vec<(RunKey, Ran)>);

impl RunHistory {
    /// Add `run` of `key` as the latest run, unless it tells an estimate
    /// nothing.
    pub fn record(&mut self, key: &RunKey, run: &RunUsage) {
        let pauses: Vec<u64> = run.pauses.iter().map(|pause| pause.as_secs()).collect();
        let ran = Ran {
            peak: run.peak_memory,
            estimate: run.estimate,
            active: Some(active(run.duration.as_secs(), &pauses)),
            whole: run.whole,
            oom_killed: run.oom_killed,
            jobs: run.curve.most_jobs(),
        };
        if Measure::Memory.observe(ran).is_some() {
            self.0.push((key.clone(), ran));
        }
    }

    /// What a run of `key` is expected to use, none while it is unknown.
    pub fn expected(&self, key: &RunKey) -> Option<Estimate> {
        estimates::estimate(self, key)
    }
}

impl Runs for RunHistory {
    fn observed(&self, scope: Scope<'_>, measure: Measure) -> Vec<Observed> {
        (self.0.iter())
            .filter(|(key, _)| scope.holds(key))
            .filter_map(|(key, ran)| {
                Some(Observed {
                    key: (key.kind().as_str().to_owned(), key.stored().text()),
                    observation: measure.observe(*ran)?,
                    jobs: ran.jobs,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
