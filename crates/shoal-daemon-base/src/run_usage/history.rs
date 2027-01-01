use shoal_curves::{Curve, Follower, Forecast, Lesson};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::runs::Estimate;

use super::{
    RunKey, RunUsage, active,
    calibration::{Measure, Ran},
    curves::{Shortfall, central_curves, missed_by},
    estimates::{self, Observed, Runs, Scope},
    outlooks::{self, Asked, OfKey},
};

#[derive(Debug, Clone, Default)]
pub struct RunHistory {
    observed: Vec<(RunKey, Ran, Option<ExecutionId>)>,
    followed: Vec<(RunKey, Vec<Followed>)>,
}

#[derive(Debug, Clone)]
struct Followed {
    matches: bool,
    shortfall: Shortfall,
    usage: RunUsage,
}

impl RunHistory {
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
        match self.followed.iter_mut().find(|(kept, _)| kept == key) {
            Some((_, runs)) => runs.push(followed),
            None => self.followed.push((key.clone(), vec![followed])),
        }
    }

    fn followed(&self, key: &RunKey) -> impl Iterator<Item = &Followed> {
        (self.followed.iter())
            .filter(move |(kept, _)| kept == key)
            .flat_map(|(_, runs)| runs.iter().rev())
    }

    pub fn forecast(&self, asked: Asked<'_>) -> Forecast {
        let of_key = || self.followed(asked.key);
        let curves = central_curves(of_key().map(|run| (run.matches, &run.usage.curve)));
        let missed_by = missed_by(of_key().map(|run| &run.shortfall));
        Forecast::new(&curves, missed_by, self.outlook_follower(asked))
    }

    fn outlook_follower(&self, asked: Asked<'_>) -> Follower {
        let keys: Vec<OfKey<'_>> = (self.followed.iter())
            .filter_map(|(other, runs)| {
                let latest_first = runs.iter().rev();
                OfKey::of(asked, other, latest_first.map(|run| run.usage.kept()))
            })
            .collect();
        outlooks::follower(&keys)
    }

    pub fn lesson(&self, key: &RunKey, run: &RunUsage) -> Option<Lesson> {
        let paused = run.pauses.iter().sum();
        self.outlook_follower(run.asked(key))
            .lesson(&run.curve, paused)
    }

    pub fn curves(&self, key: &RunKey) -> Vec<Curve> {
        central_curves((self.followed(key)).map(|run| (run.matches, &run.usage.curve)))
    }

    pub fn keys(&self) -> Vec<RunKey> {
        self.followed.iter().map(|(key, _)| key.clone()).collect()
    }

    pub fn runs(&self) -> usize {
        self.followed.iter().map(|(_, runs)| runs.len()).sum()
    }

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
