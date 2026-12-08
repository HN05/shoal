//! The recording a replay runs, read from a copy of a machine's store: the
//! waits its queue recorded, each joined to the run it started, or for an
//! agent to the stop or exit that ended it.
use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::run_usage::{RecordedRun, runs_since};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_schedule::{priority::Priority, rank::Tier};

use super::{Arrival, Recording};
use crate::queue::waits::{Started, WaitKind, store::waits_since};

/// How far apart a run's start, its end less its duration, and the start of
/// the wait it ran after may lie: the run starts once the wrapper hears of
/// its admission, and its duration leaves its pauses out.
const RUN_START_TOLERANCE: Duration = Duration::from_secs(30 * 60);

/// What a store holds of the work since a moment.
#[derive(Debug, Clone, Default)]
pub struct Recorded {
    pub waits: Vec<Started>,
    pub runs: Vec<RecordedRun>,
    /// When an agent of each space stopped or exited, the earliest first.
    pub agent_ends: Vec<(SpaceId, UnixTime)>,
}

/// What `db` holds of the work that started in the `window` before the
/// latest start it recorded.
pub fn read(db: &Connection, window: Duration) -> Result<Recorded> {
    let mut waits = waits_since(db, UnixTime::EPOCH)?;
    let since = waits
        .last()
        .map_or(UnixTime::EPOCH, |last| last.at - window);
    waits.retain(|started| started.at >= since);
    Ok(Recorded {
        waits,
        runs: runs_since(db, since)?,
        agent_ends: shoal_daemon_base::events::agent_ends(db, since)?,
    })
}

/// The recording of the work `recorded` holds, on a machine whose work may
/// use `memory` bytes, and how many waits it leaves out: those of a run the
/// runs table no longer holds.
pub fn recording(recorded: Recorded, memory: u64) -> (Recording, usize) {
    let Recorded {
        waits,
        mut runs,
        agent_ends,
    } = recorded;
    let mut ends: HashMap<SpaceId, Vec<UnixTime>> = HashMap::new();
    for (space, at) in agent_ends {
        ends.entry(space).or_default().push(at);
    }
    let mut arrivals = Vec::new();
    let mut left_out = 0;
    for (number, started) in waits.into_iter().enumerate() {
        let wait = &started.wait;
        let estimate = wait.memory.unwrap_or(0);
        let (peak, runs_for) = match wait.kind {
            WaitKind::Launch | WaitKind::Restore | WaitKind::Review => (
                estimate,
                agent_runs_for(&ends, wait.space.as_ref(), started.at),
            ),
            WaitKind::Job | WaitKind::Command | WaitKind::SeedBuild => {
                match take_run(&mut runs, &started) {
                    Some(run) => (run.usage.peak_memory, Some(run.usage.duration)),
                    None => {
                        left_out += 1;
                        continue;
                    }
                }
            }
        };
        let (priority, tier) = wait.rank.map_or((Priority::default(), Tier::New), |rank| {
            (rank.priority, rank.base)
        });
        arrivals.push(Arrival {
            id: format!("{} {number}", wait.entry).into(),
            kind: wait.kind,
            space: wait.space.clone(),
            priority,
            tier,
            at: wait.queued_at,
            light: wait.light,
            estimate,
            peak,
            runs_for,
        });
    }
    (Recording { memory, arrivals }, left_out)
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
