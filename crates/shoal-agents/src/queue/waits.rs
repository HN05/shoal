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

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    Memory,
    Unestimated,
    Disk,
    MaxHeavyAgents,
    MaxJobs,
    RepositoryLimit,
    Permits,
    Reading,
    Pressure,
    Cpu,
    Moving,
    Hub,
    UpstreamLimit,
    SeedBuild,
    Cache,
    Booking,
    /// Only waits that earlier releases recorded name this.
    Build,
    Blocked,
    Update,
    Recovery,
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
            HeldBy::OomBackoff { .. } => Self::Update,
            HeldBy::UpstreamLimit { .. } => Self::UpstreamLimit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hold {
    pub reason: WaitReason,
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    reason: WaitReason,
    since: UnixTime,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiter {
    pub kind: WaitKind,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    pub run: Option<RunKey>,
    pub queued_at: UnixTime,
    pub light: bool,
    pub pooled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitRank {
    pub priority: Priority,
    pub tier: Tier,
    pub base: Tier,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueueWait {
    pub entry: QueueEntryId,
    pub kind: WaitKind,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    pub run: Option<RunKey>,
    /// `None` for an entry that arrived after the pass read the rank.
    pub rank: Option<WaitRank>,
    pub light: bool,
    /// Admission counts a heavy agent at none, so this is what the settled
    /// agents used on average, which a replay has it hold.
    pub memory: Option<u64>,
    pub queued_at: UnixTime,
    pub holds: Vec<Hold>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pooled: bool,
}

impl QueueWait {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub at: UnixTime,
    pub wait: QueueWait,
}

#[cfg(test)]
mod tests;
