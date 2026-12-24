//! The pooled starts and CI jobs a replayed machine takes part in: the
//! offers its admission weighs, the claims that hold room while it bids,
//! and the tasks the hub granted it, which it starts first.
use std::collections::HashMap;
use std::time::Duration;

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::{placement::snapshot::Capacity, rank::QueueRank, time::UnixTime};
use shoal_schedule::snapshot;

use super::{Machine, State, Work};
use crate::queue::limits::Won;
use crate::queue::replay::seeds::SeedRun;
use crate::queue::replay::{Arrival, band};
use crate::queue::room;
use crate::queue::waits::WaitKind;

/// Where a pooled start or CI job stands on a machine that has yet to
/// start it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::queue::replay) enum Claim {
    /// The hub offers it to the `scarcity` machines that take it.
    Offered { scarcity: u32 },
    /// Admission picked it, and its claim holds its room while the machine
    /// bids, starting it in free room or only by displacing running work
    /// as `displaces` says.
    Bidding { scarcity: u32, displaces: bool },
    /// The hub granted it this machine, whose admission starts it first.
    Won,
}

impl Claim {
    /// Whether it holds room for its task: from the bid until the task
    /// starts.
    pub(super) fn holds_room(self) -> bool {
        matches!(self, Self::Bidding { .. } | Self::Won)
    }
}

/// What a pooled task did on the machine the hub granted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::queue::replay) enum PooledEvent {
    /// It started for the first time.
    Started(UnixTime),
    /// It ran whole.
    Ended(UnixTime),
}

/// A machine's bid for a pooled task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::queue::replay) struct Bidding {
    pub(in crate::queue::replay) displaces: bool,
}

impl Work {
    /// How many machines take it, as its rank reads it: one for work of
    /// this machine's own.
    pub(super) fn scarcity(&self) -> u32 {
        match self.claim {
            Some(Claim::Offered { scarcity } | Claim::Bidding { scarcity, .. }) => scarcity,
            Some(Claim::Won) | None => snapshot::PINNED,
        }
    }
}

impl Machine {
    /// Queue the pooled task `arrival`, which the hub offers the
    /// `scarcity` machines that take it, this one among them.
    pub(in crate::queue::replay) fn offer(&mut self, arrival: Arrival, scarcity: u32) {
        let since = self.now;
        self.queue(arrival, since, Some(Claim::Offered { scarcity }));
    }

    /// The pooled tasks this machine bids for, by their entry.
    pub(in crate::queue::replay) fn bids(&self) -> HashMap<QueueEntryId, Bidding> {
        (self.work.iter())
            .filter_map(|work| match work.claim {
                Some(Claim::Bidding { displaces, .. }) => {
                    Some((work.arrival.id.clone(), Bidding { displaces }))
                }
                _ => None,
            })
            .collect()
    }

    /// Record that the hub granted this machine the pooled task `id`, which
    /// runs for `runs_for` once it starts, none until the replay ends. Its
    /// curve ends where its recorded run's did, since a seed of another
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

    /// Drop the pooled task `id`, which another machine won, freeing the
    /// room its claim held.
    pub(in crate::queue::replay) fn withdraw(&mut self, id: &QueueEntryId) {
        self.work.retain(|work| work.arrival.id != *id);
    }

    /// What the pooled tasks did here since the last call, by their entry.
    pub(in crate::queue::replay) fn take_pooled_events(
        &mut self,
    ) -> Vec<(QueueEntryId, PooledEvent)> {
        std::mem::take(&mut self.pooled_events)
    }

    /// The runs of `repository`'s seed build that started here: those that
    /// ran whole, and the one that runs.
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

    /// What this machine has room for now, as its capacity report says,
    /// without its repositories.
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

    /// Bid for the offered task `id`, of the `scarcity` machines that take
    /// it, whose claim now holds its room.
    pub(super) fn bid(&mut self, id: &QueueEntryId, scarcity: u32, displaces: bool) {
        if let Some(work) = self.find(id) {
            work.claim = Some(Claim::Bidding {
                scarcity,
                displaces,
            });
        }
    }

    /// The pooled tasks the hub granted this machine that have yet to
    /// start, each in the band `ranks` put it in.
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
