use shoal_protocol::runs::Estimate;

use super::{
    RunKey, RunUsage,
    calibration::Observation,
    estimates::{self, Observed, Runs, Scope},
};

/// The runs of one repository held in memory, the earliest first, which a
/// replay extends with the runs it simulates. Its estimates are those the
/// same runs in the store give.
#[derive(Debug, Clone, Default)]
pub struct RunHistory(Vec<(RunKey, Observation)>);

impl RunHistory {
    /// Add `run` of `key` as the latest run, unless it tells an estimate
    /// nothing.
    pub fn record(&mut self, key: &RunKey, run: &RunUsage) {
        let observation = Observation::of(run.peak_memory, run.whole, run.oom_killed, run.stop);
        if let Some(observation) = observation {
            self.0.push((key.clone(), observation));
        }
    }

    /// What a run of `key` is expected to use, none while it is unknown.
    pub fn expected(&self, key: &RunKey) -> Option<Estimate> {
        estimates::estimate(self, key)
    }
}

impl Runs for RunHistory {
    fn observed(&self, scope: Scope<'_>) -> Vec<Observed> {
        (self.0.iter())
            .filter(|(key, _)| scope.holds(key))
            .map(|(key, observation)| Observed {
                key: (key.kind().as_str().to_owned(), key.stored().text()),
                observation: *observation,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
