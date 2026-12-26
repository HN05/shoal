use shoal_curves::{Curve, Follower, Forecast, Lesson};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::runs::Estimate;

use super::{
    RunKey, RunUsage, active,
    calibration::{Measure, Ran},
    curves::{Shortfall, central_curves, missed_by},
    estimates::{self, Observed, Runs, Scope},
    outlooks::{self, OfKey},
};

/// The runs of one repository held in memory, the earliest first, which a
/// replay extends with the runs it simulates. Its estimates and forecasts
/// are those the same runs in the store give.
#[derive(Debug, Clone, Default)]
pub struct RunHistory {
    /// The runs that tell an estimate something, each with its request.
    observed: Vec<(RunKey, Ran, Option<ExecutionId>)>,
    /// Every run, as a forecast reads it.
    followed: Vec<(RunKey, Followed)>,
}

/// What a forecast reads of a run.
#[derive(Debug, Clone)]
struct Followed {
    /// Whether it ran whole without the OOM killer, so a forecast matches
    /// against its curve.
    matches: bool,
    shortfall: Shortfall,
    usage: RunUsage,
}

impl RunHistory {
    /// Add `run` of `key` as the latest run, which estimates read only
    /// where it tells them something.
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
            self.observed.push((key.clone(), ran, run.request.clone()));
        }
        let followed = Followed {
            matches: run.whole && !run.oom_killed,
            shortfall: Shortfall::new(run.shortfall, run.request.clone()),
            usage: run.clone(),
        };
        self.followed.push((key.clone(), followed));
    }

    /// A forecast of a new run of `key`, as the store's runs give it.
    pub fn forecast(&self, key: &RunKey) -> Forecast {
        let of_key = || {
            (self.followed.iter().rev())
                .filter(|(kept, _)| kept == key)
                .map(|(_, followed)| followed)
        };
        let curves = central_curves(of_key().map(|run| (run.matches, &run.usage.curve)));
        let missed_by = missed_by(of_key().map(|run| &run.shortfall));
        Forecast::new(&curves, missed_by, self.outlook_follower(key))
    }

    /// Follows a new run of `key`, as the store's runs give it.
    pub fn outlook_follower(&self, key: &RunKey) -> Follower {
        let of_key = |other: RunKey| OfKey {
            relation: outlooks::relation(key, &other),
            runs: (self.followed.iter().rev())
                .filter(|(kept, _)| *kept == other)
                .map(|(_, run)| run.usage.kept())
                .collect(),
        };
        let keys: Vec<OfKey<'_>> = self.keys().into_iter().map(of_key).collect();
        outlooks::follower(&keys)
    }

    /// What `run` of `key` teaches, as [`outlooks::lesson`] reads it from
    /// the store's runs.
    pub fn lesson(&self, key: &RunKey, run: &RunUsage) -> Option<Lesson> {
        let paused = run.pauses.iter().sum();
        self.outlook_follower(key).lesson(&run.curve, paused)
    }

    /// The curves of the latest runs of `key` that ran whole, as many as a
    /// forecast reads.
    pub fn curves(&self, key: &RunKey) -> Vec<Curve> {
        let of_key = (self.followed.iter().rev()).filter(|(kept, _)| kept == key);
        central_curves(of_key.map(|(_, run)| (run.matches, &run.usage.curve)))
    }

    /// The keys that ran, each once.
    pub fn keys(&self) -> Vec<RunKey> {
        let mut keys: Vec<RunKey> = Vec::new();
        for (key, _) in &self.followed {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        keys
    }

    /// How many runs it holds, which grows as runs end.
    pub fn runs(&self) -> usize {
        self.followed.len()
    }

    /// What a run of `key` is expected to use, none while it is unknown,
    /// where it reruns the request `rerun_of` after a stop.
    pub fn expected(&self, key: &RunKey, rerun_of: Option<&ExecutionId>) -> Option<Estimate> {
        estimates::estimate(self, key, rerun_of)
    }
}

impl Runs for RunHistory {
    fn observed(&self, scope: Scope<'_>, measure: Measure) -> Vec<Observed> {
        (self.observed.iter())
            .filter(|(key, ..)| scope.holds(key))
            .filter_map(|(key, ran, request)| {
                Some(Observed {
                    key: (key.kind().as_str().to_owned(), key.stored().text()),
                    observation: measure.observe(*ran)?,
                    jobs: ran.jobs,
                    request: request.clone(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
