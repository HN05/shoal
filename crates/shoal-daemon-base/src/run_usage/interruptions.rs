use std::time::Duration;

use shoal_ids::repository_ids::RepositoryId;
use shoal_store::State;

use super::{RunKey, StoredRun, active, median};

const ENOUGH: usize = 3;

const CHANCE_DEVIATIONS: f64 = 2.0;

/// A key that no longer pauses adds no paused run that could show a failure was
/// chance.
const MIN_CHANCE_FAILURES: f64 = 1.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Interruptions {
    pub kept_by_stop: Option<f64>,
    pub failed_by_pause: Option<f64>,
    pub survived_pause: Option<Duration>,
}

impl Interruptions {
    pub fn pause_limit(&self, fixed: Duration) -> Option<Duration> {
        if self.failed_by_pause.is_some_and(|failures| failures > 0.0) {
            return None;
        }
        let limit = self
            .survived_pause
            .map_or(fixed, |survived| survived.min(fixed));
        (!limit.is_zero()).then_some(limit)
    }
}

pub fn interruptions(state: &State, repository: &RepositoryId, key: &RunKey) -> Interruptions {
    key.runs(state, repository)
        .map_or_else(Interruptions::default, |runs| of_runs(&runs.runs))
}

fn of_runs(runs: &[StoredRun]) -> Interruptions {
    Interruptions {
        kept_by_stop: kept_by_stop(runs),
        failed_by_pause: failed_by_pause(runs),
        survived_pause: survived_pause(runs),
    }
}

fn kept_by_stop(runs: &[StoredRun]) -> Option<f64> {
    let succeeded = (runs.iter()).filter(|run| !run.failed);
    let timed = succeeded.filter_map(|run| Some((run.after_stop, run.active_whole()?)));
    let (after, fresh): (Vec<_>, Vec<_>) = timed.partition(|(after, _)| *after);
    if after.len() < ENOUGH || fresh.len() < ENOUGH {
        return None;
    }
    let seconds = |runs: Vec<(bool, u64)>| {
        let mut seconds: Vec<u64> = runs.into_iter().map(|(_, seconds)| seconds).collect();
        seconds.sort_unstable();
        median(&seconds)
    };
    let (after, fresh) = (seconds(after), seconds(fresh));
    (fresh > 0).then(|| (1.0 - after as f64 / fresh as f64).clamp(0.0, 1.0))
}

fn failed_by_pause(runs: &[StoredRun]) -> Option<f64> {
    let ended = (runs.iter()).filter(|run| run.whole && !run.oom_killed);
    let (paused, unpaused): (Vec<&StoredRun>, Vec<&StoredRun>) =
        ended.partition(|run| !run.pauses.is_empty());
    if paused.len() < ENOUGH {
        return None;
    }
    let failures = |runs: &[&StoredRun]| runs.iter().filter(|run| run.failed).count() as f64;
    let unpaused_rate = match unpaused.len() {
        0 => 0.0,
        count => failures(&unpaused) / count as f64,
    };
    let paused_count = paused.len() as f64;
    let explained = unpaused_rate * paused_count + chance_failures(paused_count, unpaused_rate);
    Some((failures(&paused) - explained).max(0.0))
}

fn chance_failures(runs: f64, rate: f64) -> f64 {
    let deviation = (runs * rate * (1.0 - rate)).sqrt();
    (CHANCE_DEVIATIONS * deviation).max(MIN_CHANCE_FAILURES)
}

fn survived_pause(runs: &[StoredRun]) -> Option<Duration> {
    let ended = (runs.iter()).filter(|run| run.whole && !run.oom_killed);
    let paused: Vec<(u64, bool)> = ended
        .filter_map(|run| Some((*run.pauses.iter().max()?, run.failed)))
        .collect();
    if paused.len() < ENOUGH {
        return None;
    }
    let survived = (paused.iter())
        .filter(|(_, failed)| !failed)
        .map(|(longest, _)| *longest)
        .max()
        .unwrap_or(0);
    let failed_longer = (paused.iter()).any(|(longest, failed)| *failed && *longest > survived);
    failed_longer.then(|| Duration::from_secs(survived))
}

impl StoredRun {
    fn active_whole(&self) -> Option<u64> {
        Some(active(self.timed()?, &self.pauses))
    }
}

#[cfg(test)]
mod tests;
