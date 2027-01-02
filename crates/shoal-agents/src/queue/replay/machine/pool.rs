use std::collections::{HashMap, HashSet};
use std::time::Duration;

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::{placement::snapshot::Capacity, rank::QueueRank, time::UnixTime};
use shoal_schedule::snapshot;

use super::{Machine, State, Work};
use crate::queue::limits::{Admission, Won};
use crate::queue::pooled::ClaimedWork;
use crate::queue::replay::seeds::SeedRun;
use crate::queue::replay::{Arrival, band};
use crate::queue::room;
use crate::queue::waits::WaitKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::queue::replay) enum Claim {
    Offered { scarcity: u32 },
    Bidding { scarcity: u32, held: ClaimedWork },
    Won,
}

impl Claim {
    pub(super) fn holds_room(self) -> bool {
        matches!(self, Self::Bidding { .. } | Self::Won)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::queue::replay) enum PooledEvent {
    Started(UnixTime),
    Ended(UnixTime),
}

impl Work {
    pub(super) fn admit_to(&self, admission: &mut Admission) {
        admission.start(&self.arrival.id, self.weighed(), self.arrival.light);
    }

    pub(super) fn scarcity(&self) -> u32 {
        match self.claim {
            Some(Claim::Offered { scarcity } | Claim::Bidding { scarcity, .. }) => scarcity,
            Some(Claim::Won) | None => snapshot::PINNED,
        }
    }
}

impl Machine {
    pub(in crate::queue::replay) fn offer(&mut self, arrival: Arrival, scarcity: u32) {
        let since = self.now;
        self.queue(arrival, since, Some(Claim::Offered { scarcity }));
    }

    pub(in crate::queue::replay) fn bids(&self) -> HashSet<QueueEntryId> {
        (self.work.iter())
            .filter(|work| matches!(work.claim, Some(Claim::Bidding { .. })))
            .map(|work| work.arrival.id.clone())
            .collect()
    }

    pub(in crate::queue::replay) fn lose(&mut self, id: &QueueEntryId) {
        if let Some(work) = self.find(id)
            && let Some(Claim::Bidding { scarcity, .. }) = work.claim
        {
            work.claim = Some(Claim::Offered { scarcity });
        }
    }

    /// delay changes only the rebuild at its start.
    pub(in crate::queue::replay) fn grant(
        &mut self,
        id: &QueueEntryId,
        runs_for: Option<Duration>,
    ) {
        if let Some(work) = self.find(id) {
            work.claim = Some(Claim::Won);
            let arrival = &mut work.arrival;
            if let (Some(curve), Some(recorded), Some(runs_for)) =
                (&arrival.curve, arrival.runs_for, runs_for)
            {
                arrival.curve = Some(curve.ending_alike(recorded, runs_for));
            }
            arrival.runs_for = runs_for;
        }
    }

    pub(in crate::queue::replay) fn withdraw(&mut self, id: &QueueEntryId) {
        self.work.retain(|work| work.arrival.id != *id);
    }

    pub(in crate::queue::replay) fn take_pooled_events(
        &mut self,
    ) -> Vec<(QueueEntryId, PooledEvent)> {
        std::mem::take(&mut self.pooled_events)
    }

    pub(in crate::queue::replay) fn seed_runs(&self, repository: &RepositoryId) -> Vec<SeedRun> {
        (self.work.iter())
            .filter(|work| work.arrival.kind == WaitKind::SeedBuild)
            .filter(|work| work.arrival.repository.as_ref() == Some(repository))
            .filter_map(|work| match work.state {
                State::Running { since, .. } => Some(SeedRun::building(since)),
                State::Done { since, ended } => Some(SeedRun::ended(since, ended)),
                State::Waiting { .. } | State::TooLarge => None,
            })
            .collect()
    }

    pub(in crate::queue::replay) fn capacity(&self) -> Capacity {
        let sample = self.sample();
        let limits = self.limits(&Default::default());
        let (heavy_free, light_free) = room::free(sample.memory, &self.slots(), &limits);
        let heavy_waiting = (self.work.iter())
            .filter(|work| work.waiting() && work.claim.is_none() && !work.arrival.light)
            .filter(|work| matches!(work.arrival.kind, WaitKind::Launch | WaitKind::Restore))
            .count();
        Capacity {
            heavy_free,
            light_free,
            memory_free: room::memory_free(&sample, &limits.measured),
            heavy_waiting: heavy_waiting.try_into().unwrap_or(u32::MAX),
            ..Capacity::default()
        }
    }

    pub(super) fn bid(&mut self, id: &QueueEntryId, scarcity: u32, held: ClaimedWork) {
        if let Some(work) = self.find(id) {
            work.claim = Some(Claim::Bidding { scarcity, held });
        }
    }

    pub(super) fn won(&self, ranks: &HashMap<QueueEntryId, QueueRank>) -> Vec<Won> {
        (self.work.iter())
            .filter(|work| work.claim == Some(Claim::Won))
            .map(|work| Won {
                id: work.arrival.id.clone(),
                band: band(ranks.get(&work.arrival.id)),
                job: (work.arrival.kind == WaitKind::Job).then(|| work.job_cost()),
            })
            .collect()
    }
}
