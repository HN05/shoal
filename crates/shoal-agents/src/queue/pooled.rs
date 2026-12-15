//! The pooled starts and CI jobs the hub offers this machine's queue,
//! which admission ranks and admits beside the machine's own entries, and
//! the claims that hold room for those it picked;
//! `docs/design/queue.md#pooled-starts` says why.
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    config::modes::ModeName, priority::Priority, progress::Blocker, time::UnixTime,
};
use shoal_schedule::snapshot::{Entry, Work};

use super::ranking::entries::{Conflicting, job_work};
use crate::{capacity::JobCost, model::QueuedJob};

/// A pooled start or CI job the hub offers this machine, as its queue
/// weighs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PooledOffer {
    /// The space it records once a machine wins it.
    pub space: SpaceId,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub name: String,
    /// This machine's repository of its origin.
    pub repository: Option<RepositoryId>,
    pub priority: Option<Priority>,
    pub queued_at: UnixTime,
    /// How many joined machines fit it.
    pub scarcity: u32,
    /// The forge's job a pooled CI job runs; none for a start.
    pub job: Option<QueuedJob>,
    /// What its start waits for, which this machine judges as it does its
    /// own entries' blockers before it bids.
    pub blockers: Vec<Blocker>,
    pub blocker_revision: u64,
    /// The mode its start's agent starts in, which weighs it as a launch's
    /// does; none for a CI job or the default mode.
    pub mode: Option<ModeName>,
}

impl PooledOffer {
    /// The ID it takes among the queue's entries, which no entry of this
    /// machine's own takes.
    pub fn entry_id(&self) -> QueueEntryId {
        entry_id(&self.space)
    }

    /// Its entry as the queue's policy ranks it, arriving `arrival`th: the
    /// launch of a space no machine records yet, or a CI job, whose run
    /// `conflicting` says is on a PR head that conflicts with its base.
    pub fn ranked(&self, arrival: usize, conflicting: Conflicting<'_>) -> Result<Entry> {
        let work = match &self.job {
            Some(job) => job_work(job, job.space_ids.clone(), conflicting)?,
            None => Work::Launch {
                space: Some(self.space.clone()),
            },
        };
        Ok(Entry {
            id: self.entry_id(),
            name: self.name.clone(),
            priority: self.priority,
            work,
            queued_at: self.queued_at,
            arrival,
            repository: self.repository.clone(),
            areas: Vec::new(),
            scarcity: self.scarcity,
        })
    }
}

/// The ID the pooled task of `space` takes among the queue's entries, as
/// an offer and as a claim the hub granted.
pub(super) fn entry_id(space: &SpaceId) -> QueueEntryId {
    QueueEntryId::from(format!("pooled-{space}"))
}

/// This machine's claim of a pooled start or CI job, from its bid until
/// the hub settles its grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolClaim {
    pub space: SpaceId,
    /// The repository whose limit its room counts toward, as its bid
    /// recorded it.
    pub repository: Option<RepositoryId>,
    pub step: ClaimStep,
    pub work: ClaimedWork,
}

/// Where this machine's claim of a pooled start or CI job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimStep {
    /// Its admission picked the task, which it bids for.
    Bidding,
    /// The hub granted it the task, whose space it records.
    Claimed,
    /// It recorded the space and queued the space's launch or the job.
    Recorded,
}

/// What a pooled claim holds room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimedWork {
    /// An agent's start, which holds a heavy slot.
    Start,
    /// A light agent's start, which holds no slot.
    LightStart,
    /// A CI job expected to use `cost`, which counts as a job.
    Job(JobCost),
}

impl PoolClaim {
    /// Whether it holds a slot for its start, where the spaces in
    /// `waiting_at_once` have a launch that waits to start at once: from
    /// its bid until its launch starts, unless that launch waits in the
    /// queue as any other, once its at-once start lapsed. A CI job's claim
    /// holds no agent's slot.
    pub fn holds_slot(&self, waiting_at_once: &HashSet<SpaceId>) -> bool {
        self.work == ClaimedWork::Start
            && (self.step != ClaimStep::Recorded || waiting_at_once.contains(&self.space))
    }

    /// Whether the hub granted it the task.
    pub fn won(&self) -> bool {
        self.step != ClaimStep::Bidding
    }
}

#[cfg(test)]
mod tests;
