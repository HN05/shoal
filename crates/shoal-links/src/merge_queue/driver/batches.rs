//! The PRs of each repository's batch in flight, as this machine's driver
//! last verified it, for the status lines that say a PR is in a batch.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;

use crate::{
    Links,
    merge_queue::{driver::Drive, snapshot::Snapshot, verify::verify},
};

#[derive(Default)]
pub(crate) struct Batches {
    prs: Mutex<HashMap<RepositoryId, Vec<u64>>>,
}

impl Batches {
    /// Records the batch `snapshot` holds once its record is verified, or
    /// none. A landed batch is no longer in flight.
    pub(crate) fn observe(&self, repository: &RepositoryId, snapshot: &Snapshot) {
        let verified = match verify(snapshot) {
            std::ops::ControlFlow::Continue(Some(tip)) if !snapshot.record_landed => {
                tip.record().prs.iter().map(|pr| pr.number).collect()
            }
            _ => Vec::new(),
        };
        self.lock().insert(repository.clone(), verified);
    }

    /// Forgets the batch of a queue this machine no longer drives or
    /// observes, which then shows its PRs as queued. A failed round keeps it, since the next
    /// round reads it again.
    pub(crate) fn settle(&self, repository: &RepositoryId, drive: &Result<Drive>) {
        if matches!(
            drive,
            Ok(Drive::Off | Drive::LeftToOthers | Drive::Stopped(_))
        ) {
            self.lock().remove(repository);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<RepositoryId, Vec<u64>>> {
        self.prs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Links {
    /// Whether PR `number` is in the batch in flight of `repository`'s merge
    /// queue, as this machine last verified it.
    pub fn in_merge_queue_batch(&self, repository: &RepositoryId, number: u64) -> bool {
        let batches = self.merge_queue_batches.lock();
        batches
            .get(repository)
            .is_some_and(|prs| prs.contains(&number))
    }
}

#[cfg(test)]
mod tests;
