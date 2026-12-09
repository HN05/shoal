//! A replay of recorded work through the queue's ranking and admission, over
//! a simulated clock and a machine whose memory the work's recorded peaks
//! fill, which measures a policy against the work a machine ran.
//! `docs/design/queue.md` says what it models.
use std::{collections::HashMap, time::Duration};

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    priority::Priority,
    rank::{Band, Tier},
    scheduler::Scheduler,
};

use super::waits::{WaitKind, WaitReason};
use crate::config::machine::Schedule;

mod machine;
pub mod recording;
pub mod report;

pub use report::{Report, WaitStats, Waits};

/// How far the simulated clock moves between admission passes: within the
/// stagger, so a pass sees each start the stagger lets through.
const STEP: Duration = Duration::from_secs(5);

/// How long after the last arrival a replay of a machine's store ends,
/// whatever still waits or runs.
pub const HORIZON: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The work a machine ran, and the memory it ran in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    /// The bytes of memory below the warning threshold that work may use
    /// while none runs.
    pub memory: u64,
    pub arrivals: Vec<Arrival>,
}

/// Work that joined the queue, with what it used once it ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    pub id: QueueEntryId,
    pub kind: WaitKind,
    pub space: Option<SpaceId>,
    pub priority: Priority,
    /// The tier it had before it waited.
    pub tier: Tier,
    pub at: UnixTime,
    pub light: bool,
    /// The bytes admission counts it at.
    pub estimate: u64,
    /// The bytes it holds once it runs.
    pub peak: u64,
    /// How long it runs once it starts; none until the replay ends, as for
    /// an agent whose end the store does not hold.
    pub runs_for: Option<Duration>,
}

/// Replay `recording` with the queue ordered as `schedule` orders it, until
/// nothing is left to happen or `horizon` after the last arrival.
pub fn replay(recording: &Recording, schedule: Schedule, horizon: Duration) -> Report {
    let scheduler = super::ranking::scheduler(schedule);
    let mut arrivals = recording.arrivals.clone();
    arrivals.sort_by_key(|arrival| arrival.at);
    let Some(first) = arrivals.first().map(|arrival| arrival.at) else {
        return Report::default();
    };
    let last = arrivals.last().map_or(first, |arrival| arrival.at);
    let mut machine = machine::Machine::new(recording.memory, arrivals, first);
    while !machine.settled() && machine.now <= last + horizon {
        machine.step(scheduler.as_ref(), STEP);
    }
    machine.report()
}

/// The band `arrival`'s rank puts it in, as the queue's rank does.
fn band(rank: Option<&shoal_schedule::rank::QueueRank>) -> Band {
    rank.map_or(Band::Unranked, |rank| rank.band())
}

/// The reason `held` names, or else that no reason held it.
fn reason(held: Option<&crate::model::HeldBy>) -> WaitReason {
    held.map_or(WaitReason::Other, WaitReason::of)
}

/// The ranking of the waiting work, by entry.
type Ranks = HashMap<QueueEntryId, shoal_schedule::rank::QueueRank>;

/// Rank `snapshot` with `scheduler`, returning the entries first to start
/// first with each one's rank.
fn ranked(
    scheduler: &dyn Scheduler,
    snapshot: &shoal_schedule::snapshot::Snapshot,
) -> (Vec<QueueEntryId>, Ranks) {
    let ranked = scheduler.rank(snapshot);
    let order = ranked.iter().map(|ranked| ranked.id.clone()).collect();
    let ranks = (ranked.into_iter())
        .map(|ranked| (ranked.id, ranked.rank))
        .collect();
    (order, ranks)
}

#[cfg(test)]
mod tests;
