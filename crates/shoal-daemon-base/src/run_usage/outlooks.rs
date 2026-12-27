//! Which earlier runs a run's outlook reads, and what each run that ended
//! teaches. `docs/design/queue.md` gives the rules under Forecasts.
use std::{collections::HashSet, time::Duration};

use shoal_curves::{Curve, Earlier, Follower, Forecast, Learned, Lesson, Relation};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId};
use shoal_store::{Key, State};

use super::{
    BY_REPOSITORY, RunKey, RunUsage, RunsKind, StoredRun, active,
    calibration::{CENTRAL_RUNS, Measure},
    curves::{earlier_curves, predictions_miss_by},
};
use crate::time::UnixTime;

/// How many of the latest runs of its own key an outlook reads, and how
/// many lessons.
const OWN_RUNS: usize = CENTRAL_RUNS;

/// How many of the latest similar runs it reads at least, and of the latest
/// runs of the repository's other keys, one of each. Similar runs also take
/// the room its own leave.
const OTHER_RUNS: usize = CENTRAL_RUNS / 2;

/// The run a forecast is for.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub key: &'a RunKey,
    /// Whether arguments follow its configured command, as
    /// [`RunUsage::arguments`] keeps it.
    pub arguments: Option<bool>,
}

impl<'a> Asked<'a> {
    /// A run of `key`, which says all there is to know of it: any but a
    /// configured command, which also says whether it has arguments.
    pub fn by_key(key: &'a RunKey) -> Self {
        Self {
            key,
            arguments: None,
        }
    }
}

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
    pub(super) arguments: Option<bool>,
}

/// One key's runs, the latest first, each with how it relates to the run
/// asked for.
pub(super) struct OfKey<'a> {
    runs: Vec<(Relation, Kept<'a>)>,
}

impl<'a> OfKey<'a> {
    /// The `runs` of `key`, the latest first, for the run `asked`. Its own
    /// key's runs are the same work only where both ran with arguments or
    /// both without: a filtered test tells little of the full suite. None
    /// for a key the asked one [borrows nothing from](RunKey::borrows_from).
    pub(super) fn of(
        asked: Asked<'_>,
        key: &RunKey,
        runs: impl IntoIterator<Item = Kept<'a>>,
    ) -> Option<Self> {
        let of_key = relation(asked.key, key)?;
        let relation = |run: &Kept<'_>| match of_key {
            Relation::Same if run.arguments != asked.arguments => Relation::Similar,
            of_key => of_key,
        };
        let runs = runs.into_iter().map(|run| (relation(&run), run)).collect();
        Some(Self { runs })
    }
}

/// How the runs of `other` relate to a run of `key`, whatever their
/// arguments; none where they tell it nothing.
fn relation(key: &RunKey, other: &RunKey) -> Option<Relation> {
    if key == other {
        return Some(Relation::Same);
    }
    match (key.family(), other.family()) {
        (Some(family), Some(of_other)) if family == of_other => Some(Relation::Similar),
        _ => (key.borrows_from(&other.stored())).then_some(Relation::Repository),
    }
}

/// The earlier runs among the repository's `keys` that a new run's outlook
/// reads.
fn read<'a>(keys: &[OfKey<'a>]) -> impl Iterator<Item = (Relation, Kept<'a>)> {
    let own = latest(keys, Relation::Same, OWN_RUNS, OWN_RUNS);
    let similar = OTHER_RUNS.max(OWN_RUNS - own.len());
    [
        own,
        latest(keys, Relation::Similar, similar, similar),
        latest(keys, Relation::Repository, 1, OTHER_RUNS),
    ]
    .into_iter()
    .flatten()
}

/// Follows a new run from what the repository's `keys` ran before it.
pub(super) fn follower(keys: &[OfKey<'_>]) -> Follower {
    let earlier: Vec<Earlier<'_>> = read(keys)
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

/// The latest `most` runs of `relation`, at most `of_key` of
/// each key. A request's reruns after a stop repeat its work, so only its latest
/// run counts: one request that ran away would otherwise outweigh the rest.
fn latest<'a>(
    keys: &[OfKey<'a>],
    relation: Relation,
    of_key: usize,
    most: usize,
) -> Vec<(Relation, Kept<'a>)> {
    let mut runs: Vec<Kept<'a>> = (keys.iter())
        .flat_map(|key| {
            let related = key.runs.iter().filter(|(of_run, _)| *of_run == relation);
            once_a_request(related.map(|(_, run)| *run), |run| run.request).take(of_key)
        })
        .collect();
    runs.sort_by_key(|run| std::cmp::Reverse(run.ended_at));
    runs.truncate(most);
    runs.into_iter().map(|run| (relation, run)).collect()
}

/// The runs of `runs`, the latest first, but for those a later run of
/// their request repeated.
fn once_a_request<'a, R>(
    runs: impl Iterator<Item = R>,
    request: impl Fn(&R) -> Option<&'a ExecutionId>,
) -> impl Iterator<Item = R> {
    let mut requests = HashSet::new();
    runs.filter(move |run| request(run).is_none_or(|request| requests.insert(request)))
}

/// The places in `runs`, one key's latest first, of those an outlook may
/// read as the same work: the latest with arguments, without and of unknown
/// ones, so that many of one kind never push out the others. As for
/// estimates, a run cut short that tells no estimate anything goes.
pub(super) fn read_as_own(runs: &[StoredRun]) -> HashSet<usize> {
    let alike = |arguments: Option<bool>| {
        let alike = (runs.iter().enumerate())
            .filter(move |(_, run)| run.arguments == arguments)
            .filter(|(_, run)| run.observation(Measure::Memory).is_some());
        once_a_request(alike, |(_, run)| run.request.as_ref()).take(OWN_RUNS)
    };
    ([Some(true), Some(false), None].into_iter())
        .flat_map(alike)
        .map(|(at, _)| at)
        .collect()
}

/// The latest lessons, the closest runs' first. A request's reruns after a
/// stop repeat its work, so it teaches once.
fn lessons<'a>(keys: &[OfKey<'a>]) -> Vec<&'a Lesson> {
    let mut taught: Vec<(Relation, &Kept<'a>)> = (keys.iter())
        .flat_map(|key| key.runs.iter().map(|(relation, run)| (*relation, run)))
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

/// A forecast of the new run `asked` in `repository`, from the runs the
/// store keeps.
pub fn forecast(state: &State, repository: &RepositoryId, asked: Asked<'_>) -> Forecast {
    Forecast::new(
        &earlier_curves(state, repository, asked.key),
        predictions_miss_by(state, repository, asked.key),
        outlook_follower(state, repository, asked),
    )
}

/// Follows the new run `asked` in `repository`, from the runs the store
/// keeps.
fn outlook_follower(state: &State, repository: &RepositoryId, asked: Asked<'_>) -> Follower {
    let of_repository = state.find::<RunsKind>(&BY_REPOSITORY, &Key::new(repository.as_str()));
    let keys: Vec<OfKey<'_>> = of_repository
        .filter_map(|runs| {
            // A record of another kind's key tells nothing.
            let other = RunKey::of(runs.kind, &runs.key).ok()?;
            let kept = runs.runs.iter().map(StoredRun::kept);
            OfKey::of(asked, &other, kept)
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
    outlook_follower(state, repository, run.asked(key)).lesson(&run.curve, run.paused())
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
            arguments: self.arguments,
        }
    }
}

impl RunUsage {
    /// What a forecast of this run of `key` is asked for.
    pub(super) fn asked<'a>(&self, key: &'a RunKey) -> Asked<'a> {
        Asked {
            key,
            arguments: self.arguments,
        }
    }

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
            arguments: self.arguments,
        }
    }

    fn paused(&self) -> Duration {
        self.pauses.iter().sum()
    }
}

#[cfg(test)]
mod tests;
