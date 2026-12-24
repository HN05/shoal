//! How long each repository's queue has had no other machine announced to
//! drive it, or last heard of while the hub is away, which decides when a
//! machine without the user's login tells the user that no machine drives
//! the queue.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use shoal_ids::repository_ids::RepositoryId;

#[derive(Default)]
pub(crate) struct Absences {
    since: Mutex<HashMap<RepositoryId, Instant>>,
}

impl Absences {
    /// How long, as of a round at `now`, no other machine has been announced
    /// to drive the queue of `repository`; none while one is.
    pub(crate) fn alone_for(
        &self,
        repository: &RepositoryId,
        driven_elsewhere: bool,
        now: Instant,
    ) -> Duration {
        let mut since = self.since.lock().unwrap_or_else(PoisonError::into_inner);
        if driven_elsewhere {
            since.remove(repository);
            return Duration::ZERO;
        }
        let since = since.entry(repository.clone()).or_insert(now);
        now.saturating_duration_since(*since)
    }
}

#[cfg(test)]
mod tests;
