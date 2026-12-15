//! The admitted commands and seed builds, with what admission reserves for
//! each, which `shoal queue` lists.
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{byte_counts::ByteCount, model::Reservation, time::UnixTime};

use super::{AgentQueue, Measured, OneShot, OneShotWork, oneshot_id};
use crate::capacity::MachineCap;

/// An admitted command or seed build, with what admission reserves for it.
pub struct RunningOneShot {
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    /// The space whose work it serves; none for a seed build.
    pub serving: Option<SpaceId>,
    pub measured: Measured,
    pub requested_at: UnixTime,
    pub reservation: Reservation,
}

impl AgentQueue {
    /// Keep `cap`, what an admission pass let the machine's work use.
    pub fn keep_cap(&self, cap: MachineCap) {
        *self.cap.lock().unwrap() = cap;
    }

    pub fn cap(&self) -> MachineCap {
        *self.cap.lock().unwrap()
    }

    pub fn running_oneshots(&self) -> Vec<RunningOneShot> {
        let cap = self.cap();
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
                    requested_at: run.requested_at,
                    reservation: run.reservation(cap),
                })
            })
            .collect()
    }
}

impl OneShot {
    fn reservation(&self, cap: MachineCap) -> Reservation {
        let expected = cap.memory(self.expected().unwrap_or(0));
        Reservation {
            holds: ByteCount(self.using),
            reserves: ByteCount(expected.saturating_sub(self.using)),
            predicted_from: (self.prediction())
                .map(|prediction| u32::try_from(prediction.neighbours).unwrap_or(u32::MAX)),
        }
    }
}

#[cfg(test)]
mod tests;
