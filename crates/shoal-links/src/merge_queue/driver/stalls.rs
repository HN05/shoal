//! How long each repository's queue has waited for the same step, which
//! decides when a machine later in rank takes over from the one before it.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use shoal_ids::repository_ids::RepositoryId;

use crate::merge_queue::step::Step;

#[derive(Default)]
pub(crate) struct Stalls {
    pending: Mutex<HashMap<RepositoryId, Pending>>,
}

/// The step a round first decided, and when a round first decided it.
struct Pending {
    step: Step,
    since: Instant,
}

impl Stalls {
    /// How long the queue of `repository` has waited for `step`, which a
    /// round decided at `now`: since a round first decided it, without
    /// another step decided in between. A queue that waits for the forge
    /// waits for no step.
    pub(crate) fn waited(&self, repository: &RepositoryId, step: &Step, now: Instant) -> Duration {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if *step == Step::Wait {
            pending.remove(repository);
            return Duration::ZERO;
        }
        let pending = (pending.entry(repository.clone())).or_insert_with(|| Pending {
            step: step.clone(),
            since: now,
        });
        if pending.step != *step {
            *pending = Pending {
                step: step.clone(),
                since: now,
            };
        }
        now.saturating_duration_since(pending.since)
    }
}

#[cfg(test)]
mod tests;
