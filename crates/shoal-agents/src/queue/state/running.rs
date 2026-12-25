use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{byte_counts::ByteCount, model::Reservation, time::UnixTime};

use super::{AgentQueue, Measured, OneShot, OneShotWork, oneshot_id};
use crate::capacity::MachineCap;

pub struct RunningOneShot {
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    pub serving: Option<SpaceId>,
    pub measured: Measured,
    pub requested_at: UnixTime,
    pub has_process: bool,
    pub reservation: Reservation,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counting {
    pub cap: MachineCap,
    pub unestimated: u64,
}

impl Counting {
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
                    has_process: run.processes.is_some(),
                    reservation: run.reservation(counting),
                })
            })
            .collect()
    }
}

impl OneShot {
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
