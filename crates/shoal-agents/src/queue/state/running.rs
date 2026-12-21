//! The admitted commands and seed builds, with what admission reserves for
//! each, and how it counted the machine's memory, which `shoal queue` lists.
use std::time::Duration;

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    byte_counts::ByteCount,
    model::{MemoryAccount, PredictedEnd, Reservation},
    time::UnixTime,
};

use super::{AgentQueue, Measured, OneShot, OneShotWork, oneshot_id};
use crate::capacity::MachineCap;
use crate::queue::timeline;

/// An admitted command or seed build, with what admission reserves for it.
pub struct RunningOneShot {
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    /// The space whose work it serves; none for a seed build.
    pub serving: Option<SpaceId>,
    pub measured: Measured,
    pub requested_at: UnixTime,
    pub reservation: Reservation,
    ends_in: Option<Duration>,
    paused: bool,
}

impl RunningOneShot {
    /// When it is predicted to end from `now`, as the timeline counts it.
    pub fn end(&self, now: UnixTime) -> Option<PredictedEnd> {
        match self.paused {
            true => Some(PredictedEnd::Paused),
            false => PredictedEnd::after(self.ends_in, now),
        }
    }
}

/// How an admission pass counted builds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counting {
    /// What the machine's work may use in all.
    pub cap: MachineCap,
    /// What a build without an estimate counts at: an agent's start.
    pub unestimated: u64,
}

impl Counting {
    /// What admission reserves for a build it counts at `expected`, none
    /// while unknown, which holds `holds` now.
    pub fn reserves(self, expected: Option<u64>, holds: u64) -> u64 {
        let expected = match expected {
            Some(expected) => self.cap.memory(expected),
            None => self.unestimated,
        };
        expected.saturating_sub(holds)
    }
}

impl AgentQueue {
    pub fn keep_counting(&self, counting: Counting) {
        *self.counting.lock().unwrap() = counting;
    }

    pub fn counting(&self) -> Counting {
        *self.counting.lock().unwrap()
    }

    pub fn keep_memory_account(&self, account: Option<MemoryAccount>) {
        *self.memory_account.lock().unwrap() = account;
    }

    pub fn memory_account(&self) -> Option<MemoryAccount> {
        *self.memory_account.lock().unwrap()
    }

    pub fn running_oneshots(&self) -> Vec<RunningOneShot> {
        let counting = self.counting();
        let oneshots = self.oneshots.lock().unwrap();
        (oneshots.runs.iter())
            .filter(|(_, run)| run.admitted.borrow().is_some())
            .filter_map(|(number, run)| {
                let OneShotWork::Measured(measured) = &run.work else {
                    return None;
                };
                Some(RunningOneShot {
                    id: oneshot_id(*number),
                    repository: run.repository.clone(),
                    serving: run.serving.as_ref().map(|serving| serving.space.clone()),
                    measured: measured.clone(),
                    requested_at: run.arrival.requested_at,
                    reservation: run.reservation(counting),
                    ends_in: run.ends_in(measured),
                    paused: run.pause_state.paused(),
                })
            })
            .collect()
    }
}

impl OneShot {
    /// How long until it is predicted to end.
    fn ends_in(&self, measured: &Measured) -> Option<Duration> {
        let runs_for = measured.estimate.and_then(|estimate| estimate.runs_for());
        timeline::remaining(runs_for, self.active()?)
    }

    /// A paused command reserves nothing, as admission counts it.
    fn reservation(&self, counting: Counting) -> Reservation {
        let reserves = match self.pause_state.paused() {
            true => 0,
            false => counting.reserves(self.expected(), self.using),
        };
        Reservation {
            holds: ByteCount(self.using),
            reserves: ByteCount(reserves),
            predicted_from: (self.prediction())
                .map(|prediction| u32::try_from(prediction.neighbours).unwrap_or(u32::MAX)),
        }
    }
}

#[cfg(test)]
mod tests;
