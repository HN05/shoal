use shoal_curves::{Curve, Forecast};
use shoal_protocol::runs::Estimate;

use super::{
    RunKey, RunUsage, active,
    calibration::{Measure, Ran},
    curves::{central_curves, latest_shortfalls},
    estimates::{self, Observed, Runs, Scope},
};

/// The runs of one repository held in memory, the earliest first, which a
/// replay extends with the runs it simulates. Its estimates and forecasts
/// are those the same runs in the store give.
#[derive(Debug, Clone, Default)]
pub struct RunHistory {
    /// The runs that tell an estimate something.
    observed: Vec<(RunKey, Ran)>,
    /// Every run, as a forecast reads it.
    followed: Vec<(RunKey, Followed)>,
}

/// What a forecast reads of a run.
#[derive(Debug, Clone)]
struct Followed {
    /// Whether it ran whole without the OOM killer, so a forecast matches
    /// against its curve.
    matches: bool,
    curve: Curve,
    shortfall: Option<u64>,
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
            self.observed.push((key.clone(), ran));
        }
        let followed = Followed {
            matches: run.whole && !run.oom_killed,
            curve: run.curve.clone(),
            shortfall: run.shortfall,
        };
        self.followed.push((key.clone(), followed));
    }

    /// A forecast of a new run of `key`, as the store's runs give it; none
    /// where `key` has too few runs with curves.
    pub fn forecast(&self, key: &RunKey) -> Option<Forecast> {
        let of_key = || {
            (self.followed.iter().rev())
                .filter(|(kept, _)| kept == key)
                .map(|(_, followed)| followed)
        };
        let curves = central_curves(of_key().map(|run| (run.matches, &run.curve)));
        Forecast::new(
            &curves,
            latest_shortfalls(of_key().map(|run| run.shortfall)),
        )
    }

    /// The curves of the latest runs of `key` that ran whole, as many as a
    /// forecast reads.
    pub fn curves(&self, key: &RunKey) -> Vec<Curve> {
        let of_key = (self.followed.iter().rev()).filter(|(kept, _)| kept == key);
        central_curves(of_key.map(|(_, run)| (run.matches, &run.curve)))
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

    /// What a run of `key` is expected to use, none while it is unknown.
    pub fn expected(&self, key: &RunKey) -> Option<Estimate> {
        estimates::estimate(self, key)
    }
}

impl Runs for RunHistory {
    fn observed(&self, scope: Scope<'_>, measure: Measure) -> Vec<Observed> {
        (self.observed.iter())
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
