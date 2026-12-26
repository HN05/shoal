//! Which earlier runs a run's outlook reads, and what each run that ended
//! teaches. `docs/design/queue.md` gives the rules under Forecasts.
use std::{collections::HashSet, time::Duration};

use shoal_curves::{Curve, Earlier, Follower, Forecast, Learned, Lesson, Relation};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId};
use shoal_store::{Key, State};

use super::{
    BY_REPOSITORY, RunKey, RunUsage, RunsKind, StoredRun, active,
    calibration::CENTRAL_RUNS,
    curves::{earlier_curves, predictions_miss_by},
};
use crate::time::UnixTime;

/// How many of the latest runs of its own key an outlook reads, and how
/// many lessons.
const OWN_RUNS: usize = CENTRAL_RUNS;

/// How many of the latest runs of other keys of its family it reads, and
/// of the latest runs of the repository's other keys, one of each.
const OTHER_RUNS: usize = CENTRAL_RUNS / 2;

/// A run as an outlook reads it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Kept<'a> {
    pub(super) ended_at: UnixTime,
    pub(super) curve: &'a Curve,
    pub(super) peak: u64,
    pub(super) active: Duration,
    pub(super) paused: Duration,
    /// Whether it ran to its end without the OOM killer.
    pub(super) whole: bool,
    pub(super) lesson: Option<&'a Lesson>,
    pub(super) request: Option<&'a ExecutionId>,
}

/// One key's runs, the latest first.
pub(super) struct OfKey<'a> {
    pub(super) relation: Relation,
    pub(super) runs: Vec<Kept<'a>>,
}

/// How the runs of `other` relate to a run of `key`.
pub(super) fn relation(key: &RunKey, other: &RunKey) -> Relation {
    if key == other {
        return Relation::Same;
    }
    match (key.family(), other.family()) {
        (Some(family), Some(of_other)) if family == of_other => Relation::Similar,
        _ => Relation::Repository,
    }
}

/// Follows a new run from what the repository's `keys` ran before it.
pub(super) fn follower(keys: &[OfKey<'_>]) -> Follower {
    let earlier: Vec<Earlier<'_>> = [
        latest(keys, Relation::Same, OWN_RUNS, OWN_RUNS),
        latest(keys, Relation::Similar, OTHER_RUNS, OTHER_RUNS),
        latest(keys, Relation::Repository, 1, OTHER_RUNS),
    ]
    .into_iter()
    .flatten()
    .map(|(relation, run)| Earlier {
        curve: run.curve,
        peak: run.peak,
        active: run.active,
        paused: run.paused,
        whole: run.whole,
        relation,
    })
    .collect();
    Follower::new(&earlier, &Learned::from_lessons(lessons(keys)))
}

/// The latest `most` runs of the keys of `relation`, at most `of_key` of
/// each. A request's reruns after a stop repeat its work, so only its latest
/// run counts: one request that ran away would otherwise outweigh the rest.
fn latest<'a>(
    keys: &[OfKey<'a>],
    relation: Relation,
    of_key: usize,
    most: usize,
) -> Vec<(Relation, Kept<'a>)> {
    let related = keys.iter().filter(|key| key.relation == relation);
    let mut runs: Vec<Kept<'a>> = related
        .flat_map(|key| once_a_request(&key.runs).take(of_key).copied())
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run.ended_at));
    runs.truncate(most);
    runs.into_iter().map(|run| (relation, run)).collect()
}

/// The runs of `runs`, the latest first, but for those a later run of
/// their request repeated.
fn once_a_request<'r, 'a>(runs: &'r [Kept<'a>]) -> impl Iterator<Item = &'r Kept<'a>> {
    let mut requests = HashSet::new();
    runs.iter()
        .filter(move |run| run.request.is_none_or(|request| requests.insert(request)))
}

/// The latest lessons, the closest keys' first. A request's reruns after a
/// stop repeat its work, so it teaches once.
fn lessons<'a>(keys: &[OfKey<'a>]) -> Vec<&'a Lesson> {
    let mut taught: Vec<(Relation, &Kept<'a>)> = (keys.iter())
        .flat_map(|key| key.runs.iter().map(|run| (key.relation, run)))
        .collect();
    taught.sort_by_key(|(relation, run)| (*relation, std::cmp::Reverse(run.ended_at)));
    let mut requests = HashSet::new();
    (taught.into_iter())
        .filter_map(|(_, run)| Some((run.lesson?, run.request)))
        .filter(|(_, request)| request.is_none_or(|request| requests.insert(request)))
        .map(|(lesson, _)| lesson)
        .take(OWN_RUNS)
        .collect()
}

/// A forecast of a new run of `key` in `repository`, from the runs the
/// store keeps.
pub fn forecast(state: &State, repository: &RepositoryId, key: &RunKey) -> Forecast {
    Forecast::new(
        &earlier_curves(state, repository, key),
        predictions_miss_by(state, repository, key),
        outlook_follower(state, repository, key),
    )
}

/// Follows a new run of `key` in `repository`, from the runs the store
/// keeps.
fn outlook_follower(state: &State, repository: &RepositoryId, key: &RunKey) -> Follower {
    let of_repository = state.find::<RunsKind>(&BY_REPOSITORY, &Key::new(repository.as_str()));
    let keys: Vec<OfKey<'_>> = of_repository
        .filter_map(|runs| {
            // A record of another kind's key tells nothing.
            let other = RunKey::of(runs.kind, &runs.key).ok()?;
            Some(OfKey {
                relation: relation(key, &other),
                runs: runs.runs.iter().map(StoredRun::kept).collect(),
            })
        })
        .collect();
    follower(&keys)
}

/// What `run` of `key` in `repository` teaches, read from the runs that
/// ended before it; none where they or its curve say too little.
fn lesson(
    state: &State,
    repository: &RepositoryId,
    key: &RunKey,
    run: &RunUsage,
) -> Option<Lesson> {
    outlook_follower(state, repository, key).lesson(&run.curve, run.paused())
}

/// `run` of `key` in `repository`, which just ended, with its [`lesson`].
pub fn with_lesson(
    state: &State,
    repository: &RepositoryId,
    key: &RunKey,
    run: RunUsage,
) -> RunUsage {
    RunUsage {
        lesson: lesson(state, repository, key, &run),
        ..run
    }
}

impl StoredRun {
    fn kept(&self) -> Kept<'_> {
        let seconds = self.duration.unwrap_or(0);
        let active = active(seconds, &self.pauses);
        Kept {
            ended_at: self.ended_at,
            curve: &self.curve,
            peak: self.peak_memory,
            active: Duration::from_secs(active),
            paused: Duration::from_secs(seconds - active),
            whole: self.whole && !self.oom_killed,
            lesson: self.lesson.as_ref(),
            request: self.request.as_ref(),
        }
    }
}

impl RunUsage {
    pub(super) fn kept(&self) -> Kept<'_> {
        let paused = self.paused().min(self.duration);
        Kept {
            ended_at: self.ended_at,
            curve: &self.curve,
            peak: self.peak_memory,
            active: self.duration - paused,
            paused,
            whole: self.whole && !self.oom_killed,
            lesson: self.lesson.as_ref(),
            request: self.request.as_ref(),
        }
    }

    fn paused(&self) -> Duration {
        self.pauses.iter().sum()
    }
}

#[cfg(test)]
mod tests;
