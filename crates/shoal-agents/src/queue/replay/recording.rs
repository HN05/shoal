//! The recording a replay runs, read from a copy of a machine's store: the
//! waits its queue recorded, each joined to the run it started, or for an
//! agent to the stop or exit that ended it.
use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use serde::Serialize;
use shoal_daemon_base::run_usage::{RecordedRun, RunHistory, RunStop, runs_since};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{priority::Priority, rank::Tier, time::UnixTime};
use shoal_store::Read;

use super::{Arrival, Memory, Outside, Recording, RunOf};
use crate::outside_memory::{self, Origin};
use crate::queue::waits::{Started, WaitKind, store::waits_since};

/// How far apart a run's start, its end less its duration, and the start of
/// the wait it ran after may lie: the run starts once the wrapper hears of
/// its admission, and its duration leaves its pauses out.
const RUN_START_TOLERANCE: Duration = Duration::from_secs(30 * 60);

/// What a store holds of the work since a moment, with every run it keeps.
#[derive(Debug, Clone, Default)]
pub struct Recorded {
    pub waits: Vec<Started>,
    /// The earliest ended first.
    pub runs: Vec<RecordedRun>,
    /// When an agent of each space stopped or exited, the earliest first.
    pub agent_ends: Vec<(SpaceId, UnixTime)>,
    /// The origins of memory outside Shoal's work the store keeps.
    pub origins: Vec<Origin>,
    /// When the queue took each seed build it recorded, by its repository,
    /// those before the window included: the moves of the repository's
    /// default branch.
    pub seed_requests: Vec<(RepositoryId, UnixTime)>,
}

/// What `db` holds of the work that started in the `window` before the
/// latest start it recorded.
pub fn read(db: &Read<'_>, window: Duration) -> Result<Recorded> {
    let since = latest_start(db).map_or(UnixTime::EPOCH, |latest| latest - window);
    read_since(db, since)
}

/// The latest start of work `db` recorded, none where it recorded none.
pub fn latest_start(db: &Read<'_>) -> Option<UnixTime> {
    let waits = waits_since(db.state(), UnixTime::EPOCH);
    waits.last().map(|last| last.at)
}

/// What `db` holds of the work that started from `since` on.
pub fn read_since(db: &Read<'_>, since: UnixTime) -> Result<Recorded> {
    let mut waits = waits_since(db.state(), UnixTime::EPOCH);
    let seed_requests = (waits.iter())
        .filter(|started| started.wait.kind == WaitKind::SeedBuild)
        .filter_map(|started| Some((started.wait.repository.clone()?, started.wait.queued_at)))
        .collect();
    waits.retain(|started| started.at >= since);
    Ok(Recorded {
        waits,
        runs: runs_since(db.state(), UnixTime::EPOCH)?,
        agent_ends: shoal_daemon_base::events::agent_ends(db, since)?,
        origins: outside_memory::origins(db.state()),
        seed_requests,
    })
}

/// The recording of the work `recorded` holds, on a machine of `memory`,
/// and the waits it leaves out.
pub fn recording(recorded: Recorded, memory: Memory) -> (Recording, LeftOut) {
    recording_from(recorded, memory, None)
}

/// The recording of the work `recorded` holds, on a machine of `memory`
/// whose replay begins at `start` with the other machines of a network,
/// and the waits it leaves out.
pub fn recording_at(recorded: Recorded, memory: Memory, start: UnixTime) -> (Recording, LeftOut) {
    recording_from(recorded, memory, Some(start))
}

/// The recording of `recorded` on a machine of `memory`, whose runs and
/// memory outside Shoal that came before `start` tell what the replay
/// knows as it begins. Without `start`, the runs split at the first wait
/// and the memory outside at the first arrival the recording keeps.
fn recording_from(
    recorded: Recorded,
    memory: Memory,
    start: Option<UnixTime>,
) -> (Recording, LeftOut) {
    let Recorded {
        waits,
        runs,
        agent_ends,
        origins,
        seed_requests: _,
    } = recorded;
    let first = start.or_else(|| waits.iter().map(|started| started.wait.queued_at).min());
    let (before, mut runs): (Vec<_>, Vec<_>) =
        (runs.into_iter()).partition(|run| first.is_some_and(|first| run.usage.ended_at < first));
    let mut ends: HashMap<SpaceId, Vec<UnixTime>> = HashMap::new();
    for (space, at) in agent_ends {
        ends.entry(space).or_default().push(at);
    }
    let mut arrivals = Vec::new();
    let mut left_out = LeftOut::default();
    for (number, started) in waits.into_iter().enumerate() {
        let wait = &started.wait;
        let (peak, runs_for) = match wait.kind {
            WaitKind::Launch | WaitKind::Restore | WaitKind::Review => (
                wait.memory.unwrap_or(0),
                agent_runs_for(&ends, wait.space.as_ref(), started.at),
            ),
            WaitKind::Job | WaitKind::Command | WaitKind::SeedBuild => {
                match take_run(&mut runs, &started) {
                    Some(run) if stopped_by_shoal(&run) => {
                        left_out.stopped += 1;
                        continue;
                    }
                    Some(run) => (run.usage.peak_memory, Some(run.usage.duration)),
                    None => {
                        left_out.lost += 1;
                        continue;
                    }
                }
            }
        };
        let (priority, tier) = wait.rank.map_or((Priority::default(), Tier::New), |rank| {
            (rank.priority, rank.base)
        });
        let run = (wait.repository.clone())
            .zip(wait.run.clone())
            .map(|(repository, key)| RunOf { repository, key });
        arrivals.push(Arrival {
            id: format!("{} {number}", wait.entry).into(),
            kind: wait.kind,
            repository: wait.repository.clone(),
            space: wait.space.clone(),
            priority,
            tier,
            at: wait.queued_at,
            light: wait.light,
            run,
            estimate: wait.memory,
            peak,
            runs_for,
            started_at: started.at,
            pooled: wait.pooled,
        });
    }
    let arrived = start.or_else(|| arrivals.iter().map(|arrival| arrival.at).min());
    let recording = Recording {
        memory,
        outside: outside(origins, arrived),
        arrivals,
        history: histories(before),
    };
    (recording, left_out)
}

/// The waits a recording leaves out, each of a CI job, command or seed
/// build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    /// Those whose run the store no longer keeps.
    pub lost: usize,
    /// Those whose run Shoal stopped, for protection or higher-ranked work,
    /// whose stops the replay makes itself.
    pub stopped: usize,
}

/// Whether Shoal cut `run` short for a reason the replay decides itself.
fn stopped_by_shoal(run: &RecordedRun) -> bool {
    matches!(
        run.usage.stop,
        Some(RunStop::Protection | RunStop::Displaced | RunStop::LongPause)
    )
}

/// What `runs`, the earliest ended first, tell each repository's
/// estimates.
fn histories(runs: Vec<RecordedRun>) -> HashMap<RepositoryId, RunHistory> {
    let mut histories: HashMap<RepositoryId, RunHistory> = HashMap::new();
    for run in runs {
        (histories.entry(run.repository))
            .or_default()
            .record(&run.key, &run.usage);
    }
    histories
}

/// What `origins` tell of memory outside Shoal's work in a replay from
/// `first`: those that ended by then start its margin, as the daemon knew
/// them, and the others how far it grew past the first of their readings,
/// which the memory the replay is given counts.
fn outside(mut origins: Vec<Origin>, first: Option<UnixTime>) -> Outside {
    origins.sort_by_key(|origin| origin.at);
    let (before, during): (Vec<_>, Vec<_>) = (origins.into_iter())
        .partition(|origin| first.is_none_or(|first| origin.ended_at() <= first));
    let baseline = during.first().map_or(0, |origin| origin.outside);
    let growth = (during.iter())
        .map(|origin| (origin.at, origin.outside.saturating_sub(baseline)))
        .collect();
    Outside { before, growth }
}

/// How long an agent of `space` that started at `started` ran: until the
/// first stop or exit of an agent there after it, none without one.
fn agent_runs_for(
    ends: &HashMap<SpaceId, Vec<UnixTime>>,
    space: Option<&SpaceId>,
    started: UnixTime,
) -> Option<Duration> {
    let end = (ends.get(space?)?.iter()).find(|end| **end >= started)?;
    Some(end.duration_since(started))
}

/// Take out of `runs` the run that `started` started: of its repository's
/// runs of its key, the one whose start lies nearest its start, within
/// [`RUN_START_TOLERANCE`].
fn take_run(runs: &mut Vec<RecordedRun>, started: &Started) -> Option<RecordedRun> {
    let wait = &started.wait;
    let (repository, key) = (wait.repository.as_ref()?, wait.run.as_ref()?);
    let gap = |run: &RecordedRun| {
        let start = run.usage.ended_at - run.usage.duration;
        start.abs_diff(started.at)
    };
    let (index, _) = (runs.iter().enumerate())
        .filter(|(_, run)| run.repository == *repository && run.key == *key)
        .map(|(index, run)| (index, gap(run)))
        .filter(|(_, gap)| *gap <= RUN_START_TOLERANCE)
        .min_by_key(|(_, gap)| *gap)?;
    Some(runs.swap_remove(index))
}

#[cfg(test)]
mod tests;
