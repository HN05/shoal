//! The pooled starts the hub offers this machine's queue, which admission
//! ranks and admits beside the machine's own entries, and the claims that
//! hold a slot for those it picked; `docs/design/queue.md#pooled-starts`
//! says why.
use std::collections::HashSet;

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    priority::Priority,
    snapshot::{Entry, Work},
};

/// A pooled start the hub offers this machine, as its queue weighs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PooledOffer {
    /// The space it records once a machine wins it.
    pub space: SpaceId,
    pub name: String,
    /// This machine's repository of its origin.
    pub repository: Option<RepositoryId>,
    pub priority: Option<Priority>,
    pub queued_at: UnixTime,
    /// How many joined machines fit it.
    pub scarcity: u32,
}

impl PooledOffer {
    /// The ID it takes among the queue's entries, which no entry of this
    /// machine's own takes.
    pub fn entry_id(&self) -> QueueEntryId {
        entry_id(&self.space)
    }

    /// Its entry as the queue's policy ranks it, arriving `arrival`th: the
    /// launch of a space no machine records yet.
    pub fn ranked(&self, arrival: usize) -> Entry {
        Entry {
            id: self.entry_id(),
            name: self.name.clone(),
            priority: self.priority,
            work: Work::Launch {
                space: Some(self.space.clone()),
            },
            queued_at: self.queued_at,
            arrival,
            prompt_cache_until: None,
            repository: self.repository.clone(),
            areas: Vec::new(),
            scarcity: self.scarcity,
        }
    }
}

/// The ID the pooled start of `space` takes among the queue's entries, as
/// an offer and as a claim the hub granted.
pub(super) fn entry_id(space: &SpaceId) -> QueueEntryId {
    QueueEntryId::from(format!("pooled-{space}"))
}

/// This machine's claim of a pooled start, from its bid until the hub
/// settles its grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolClaim {
    pub space: SpaceId,
    /// The repository whose limit its slot counts toward, as its bid
    /// recorded it.
    pub repository: Option<RepositoryId>,
    pub step: ClaimStep,
}

/// Where this machine's claim of a pooled start stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimStep {
    /// Its admission picked the start, which it bids for.
    Bidding,
    /// The hub granted it the start, whose space it records.
    Claimed,
    /// It recorded the space and queued the space's launch.
    Recorded,
}

impl PoolClaim {
    /// Whether it holds a slot for its start, where the spaces in
    /// `waiting_at_once` have a launch that waits to start at once: from
    /// its bid until its launch starts, unless that launch waits in the
    /// queue as any other, once its at-once start lapsed.
    pub fn holds_slot(&self, waiting_at_once: &HashSet<SpaceId>) -> bool {
        self.step != ClaimStep::Recorded || waiting_at_once.contains(&self.space)
    }

    /// Whether the hub granted it the start.
    pub fn won(&self) -> bool {
        self.step != ClaimStep::Bidding
    }
}

#[cfg(test)]
mod tests;
