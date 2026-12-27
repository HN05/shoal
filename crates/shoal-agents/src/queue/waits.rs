//! What held each queue entry back until admission started it, which the
//! queue records as the entry leaves for its start. `docs/design/queue.md`
//! says what it records and why.
use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::run_usage::RunKey;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{priority::Priority, rank::Tier, time::UnixTime};

use crate::model::HeldBy;

pub mod store;
pub mod waiters;

/// What held a waiting entry back at an admission pass.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// Memory below the warning threshold, once the work ranked above it
    /// took its share.
    Memory,
    /// A waiting build, while its estimate, or that of one ranked above
    /// it, was unknown.
    Unestimated,
    Disk,
    MaxHeavyAgents,
    MaxJobs,
    RepositoryLimit,
    Permits,
    /// A reading admission needs was missing.
    Reading,
    /// Memory was past its stop level, or stalled past it.
    Pressure,
    Cpu,
    Moving,
    Hub,
    UpstreamLimit,
    /// The seed build of its build inputs.
    SeedBuild,
    /// An exclusive cache that others held or took first.
    Cache,
    /// A build ranked above it, booked to start before this one would
    /// end.
    Booking,
    /// A build ranked above it that waited for memory, which held agents
    /// back in the waits earlier releases recorded.
    Build,
    /// Its blockers.
    Blocked,
    /// A restore waited for an update for its stopped agent.
    Update,
    /// Healthy readings after a stop.
    Recovery,
    /// Nothing the pass names, such as the stagger between starts.
    Other,
}

impl WaitReason {
    pub fn of(held: &HeldBy) -> Self {
        match held {
            HeldBy::Memory { .. } | HeldBy::Booked { .. } => Self::Memory,
            HeldBy::BehindBooking { .. } => Self::Booking,
            HeldBy::Unestimated | HeldBy::BehindUnestimated => Self::Unestimated,
            HeldBy::Disk | HeldBy::DiskRecovery => Self::Disk,
            HeldBy::ItemsClaimed | HeldBy::NoWaitingWrapper | HeldBy::RestoringPlace => Self::Other,
            HeldBy::MaxHeavyAgents => Self::MaxHeavyAgents,
            HeldBy::MaxJobs => Self::MaxJobs,
            HeldBy::RepositoryLimit => Self::RepositoryLimit,
            HeldBy::Permits => Self::Permits,
            HeldBy::Reading { .. } => Self::Reading,
            HeldBy::Pressure => Self::Pressure,
            HeldBy::Cpu { .. } => Self::Cpu,
            HeldBy::Moving => Self::Moving,
            HeldBy::Hub => Self::Hub,
            HeldBy::Warming { .. } => Self::SeedBuild,
            HeldBy::CachesBusy { .. } => Self::Cache,
            HeldBy::Recovery => Self::Recovery,
            // Its restore waits for its backoff as for an update.
            HeldBy::OomBackoff { .. } => Self::Update,
            HeldBy::UpstreamLimit { .. } => Self::UpstreamLimit,
        }
    }
}

/// How long one reason held an entry back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hold {
    pub reason: WaitReason,
    pub seconds: u64,
}

/// The reasons the admission passes saw hold a waiting entry back, from the
/// first pass this daemon saw it wait in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    /// What held it at the latest pass, and since which pass.
    reason: WaitReason,
    since: UnixTime,
    /// How long each earlier reason held it.
    held: BTreeMap<WaitReason, Duration>,
}

impl Tally {
    fn new(reason: WaitReason, now: UnixTime) -> Self {
        Self {
            reason,
            since: now,
            held: BTreeMap::new(),
        }
    }

    /// The tally once a pass at `now` saw `reason` hold the entry: the
    /// latest reason held it until then.
    fn observe(mut self, reason: WaitReason, now: UnixTime) -> Self {
        if reason != self.reason {
            self.close(now);
            (self.reason, self.since) = (reason, now);
        }
        self
    }

    fn close(&mut self, now: UnixTime) {
        *self.held.entry(self.reason).or_default() += now.duration_since(self.since);
    }

    /// How long each reason held the entry, which left the queue at `now`,
    /// leaving out those that held it for less than a second.
    pub fn holds(mut self, now: UnixTime) -> Vec<Hold> {
        self.close(now);
        (self.held.into_iter())
            .map(|(reason, held)| Hold {
                reason,
                seconds: held.as_secs(),
            })
            .filter(|hold| hold.seconds > 0)
            .collect()
    }
}

/// The tallies once a pass at `now` saw `reasons` hold its waiting entries
/// back and admitted `admitted`. An admitted entry keeps its tally for its
/// record; that of an entry the pass neither saw wait nor admitted goes.
pub fn observed(
    mut tallies: HashMap<QueueEntryId, Tally>,
    now: UnixTime,
    reasons: HashMap<QueueEntryId, WaitReason>,
    admitted: &[QueueEntryId],
) -> HashMap<QueueEntryId, Tally> {
    let mut next: HashMap<QueueEntryId, Tally> = (reasons.into_iter())
        .map(|(id, reason)| {
            let tally = match tallies.remove(&id) {
                Some(tally) => tally.observe(reason, now),
                None => Tally::new(reason, now),
            };
            (id, tally)
        })
        .collect();
    for id in admitted {
        if let Some(tally) = tallies.remove(id) {
            next.insert(id.clone(), tally);
        }
    }
    next
}

/// What an entry starts.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WaitKind {
    Launch,
    Restore,
    Job,
    Review,
    Command,
    SeedBuild,
}

/// What admission knows of a waiting entry before its pass, which the
/// entry's record keeps once it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiter {
    pub kind: WaitKind,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    /// The run a CI job, command or seed build starts, by the key its
    /// runs are kept under.
    pub run: Option<RunKey>,
    pub queued_at: UnixTime,
    /// Whether it starts a light agent.
    pub light: bool,
    /// Whether this machine claimed it from the hub's pool.
    pub pooled: bool,
}

/// An entry's rank at the pass that started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitRank {
    pub priority: Priority,
    pub tier: Tier,
    /// The tier it had before it took rank from other work.
    pub base: Tier,
}

/// What an entry waited for until admission started it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueueWait {
    pub entry: QueueEntryId,
    pub kind: WaitKind,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    pub run: Option<RunKey>,
    /// None for an entry that arrived after the pass read the rank.
    pub rank: Option<WaitRank>,
    pub light: bool,
    /// The bytes of memory admission counted it at, none where it measured
    /// no memory. For a heavy agent, which it counts at none, what the
    /// settled agents used on average, which a replay has it hold; none for
    /// a light one.
    pub memory: Option<u64>,
    pub queued_at: UnixTime,
    /// How long each reason held it back, from the first pass this daemon
    /// saw it wait in.
    pub holds: Vec<Hold>,
    /// Whether this machine claimed it from the hub's pool, which a replay
    /// of several machines places again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pooled: bool,
}

impl QueueWait {
    /// The record of the entry `id`, which `waiter` describes, once it
    /// starts with `rank` after `holds`, counted at `memory`.
    pub fn new(
        id: QueueEntryId,
        waiter: Waiter,
        rank: Option<WaitRank>,
        memory: Option<u64>,
        holds: Vec<Hold>,
    ) -> Self {
        Self {
            entry: id,
            kind: waiter.kind,
            repository: waiter.repository,
            space: waiter.space,
            run: waiter.run,
            rank,
            light: waiter.light,
            memory: memory.filter(|_| !waiter.light),
            queued_at: waiter.queued_at,
            holds,
            pooled: waiter.pooled,
        }
    }
}

/// A recorded wait, with when its entry started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub at: UnixTime,
    pub wait: QueueWait,
}

#[cfg(test)]
mod tests;
