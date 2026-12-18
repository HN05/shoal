//! What stopping or pausing a key's runs costs them, as its recorded runs
//! show. `docs/design/protection.md` says how an overrun weighs it.
use std::time::Duration;

use shoal_ids::repository_ids::RepositoryId;
use shoal_store::State;

use super::{RunKey, StoredRun, active, median};

/// How many runs a share reads at least before it counts.
const ENOUGH: usize = 3;

/// How many standard deviations of the predicted count of paused runs that
/// fail chance explains.
const CHANCE_DEVIATIONS: f64 = 2.0;

/// The fewest paused runs that may fail beyond the predicted count as
/// chance: a key that no longer pauses adds no paused run that could show
/// a failure was chance.
const MIN_CHANCE_FAILURES: f64 = 1.0;

/// What interrupting a run of a key costs, from the key's recorded runs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Interruptions {
    /// The share of a whole run that a run after a stop no longer takes,
    /// since its build tool kept it; none before enough runs after a stop.
    pub kept_by_stop: Option<f64>,
    /// How many more paused runs failed than the failure rate of the key's
    /// other runs and chance explain; none before enough paused runs.
    pub failed_by_pause: Option<f64>,
    /// The longest pause a whole run survived, where a run failed after a
    /// longer one; none before enough paused runs, or while no failure
    /// shows that its runs survive pauses only so long.
    pub survived_pause: Option<Duration>,
}

impl Interruptions {
    /// How long a pause of a run may last, at most `fixed`: none where its
    /// key's paused runs failed more often than chance explains, or survived
    /// no pause, so the run stops rather than pauses.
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

/// What interrupting a run of `key` in `repository` costs, as its kept runs
/// show.
pub fn interruptions(state: &State, repository: &RepositoryId, key: &RunKey) -> Interruptions {
    key.runs(state, repository)
        .map_or_else(Interruptions::default, |runs| of_runs(&runs.runs))
}

/// What interrupting a run costs, as `runs` of one key show.
fn of_runs(runs: &[StoredRun]) -> Interruptions {
    Interruptions {
        kept_by_stop: kept_by_stop(runs),
        failed_by_pause: failed_by_pause(runs),
        survived_pause: survived_pause(runs),
    }
}

/// The share of a whole run's time that whole runs after a stop no longer
/// take, by the medians of each: what the build tool kept across the stop.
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

/// How many more of the runs that ended on their own after a pause failed
/// than the failure rate of those without one and chance explain.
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

/// How many failures beyond the predicted count chance explains among
/// `runs` runs that each fail at `rate`, by the binomial count's standard
/// deviation.
fn chance_failures(runs: f64, rate: f64) -> f64 {
    let deviation = (runs * rate * (1.0 - rate)).sqrt();
    (CHANCE_DEVIATIONS * deviation).max(MIN_CHANCE_FAILURES)
}

/// The longest pause that a whole run that succeeded survived, where a
/// run failed after a longer pause.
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
    /// The seconds it ran of its own time, its pauses left out, where it
    /// ran whole.
    fn active_whole(&self) -> Option<u64> {
        Some(active(self.timed()?, &self.pauses))
    }
}

#[cfg(test)]
mod tests;
