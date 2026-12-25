use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    config::modes::ModeName, priority::Priority, progress::Blocker, rank::CarriedRank,
    time::UnixTime,
};
use shoal_schedule::snapshot::{Entry, Space, Steps, Work};

use super::ranking::entries::{Conflicting, job_work};
use crate::{capacity::JobCost, model::QueuedJob};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PooledOffer {
    pub space: SpaceId,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub name: String,
    pub repository: Option<RepositoryId>,
    pub priority: Option<Priority>,
    pub queued_at: UnixTime,
    pub scarcity: u32,
    pub job: Option<QueuedJob>,
    pub blockers: Vec<Blocker>,
    pub blocker_revision: u64,
    pub mode: Option<ModeName>,
    /// `None` for any task but a space handed over, whose rank the machine it
    /// left gave.
    pub rank: Option<CarriedRank>,
}

impl PooledOffer {
    pub fn entry_id(&self) -> QueueEntryId {
        entry_id(&self.space)
    }

    /// Keeps the priority, own tier and creation its machine ranked it by, so
    /// it keeps its place among the work here.
    pub fn carried_space(&self) -> Option<(SpaceId, Space)> {
        let rank = self.rank?;
        let space = Space {
            label: self.name.clone(),
            priority: rank.priority,
            tier: rank.tier,
            steps: Steps::default(),
            created_at: rank.created_at,
            awaits_seed: false,
        };
        Some((self.space.clone(), space))
    }

    pub fn ranked(&self, conflicting: Conflicting<'_>) -> Result<Entry> {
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
            arrival: 0,
            repository: self.repository.clone(),
            areas: Vec::new(),
            scarcity: self.scarcity,
            // Only a CI job no other machine may win waits for a warming.
            awaits: Vec::new(),
        })
    }
}

pub(super) fn entry_id(space: &SpaceId) -> QueueEntryId {
    QueueEntryId::from(format!("pooled-{space}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolClaim {
    pub space: SpaceId,
    pub repository: Option<RepositoryId>,
    pub step: ClaimStep,
    pub work: ClaimedWork,
    pub asked_at_once: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimStep {
    Bidding,
    Claimed,
    Recorded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimedWork {
    Start,
    LightStart,
    Job(JobCost),
}

impl PoolClaim {
    /// From its bid until its launch starts, unless that launch waits in the
    /// queue as any other, once its at-once start lapsed.
    pub fn holds_slot(&self, waiting_at_once: &HashSet<SpaceId>) -> bool {
        self.work == ClaimedWork::Start
            && (self.step != ClaimStep::Recorded || waiting_at_once.contains(&self.space))
    }

    pub fn won(&self) -> bool {
        self.step != ClaimStep::Bidding
    }
}

#[cfg(test)]
mod tests;
