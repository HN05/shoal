use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};

use shoal_ids::queue_entry_ids::QueueEntryId;

use super::lock;

/// The claimed jobs whose end the runner could not settle, with the error the
/// last pass met.
#[derive(Default)]
pub struct StuckJobs(Mutex<HashMap<QueueEntryId, String>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    /// The job's first failure since it last got through.
    New,
    /// The same job failed otherwise than in the last pass.
    Changed,
    Repeated,
}

impl StuckJobs {
    pub(super) fn failed(&self, id: &QueueEntryId, error: String) -> Failure {
        match lock(&self.0).insert(id.clone(), error.clone()) {
            None => Failure::New,
            Some(last) if last == error => Failure::Repeated,
            Some(_) => Failure::Changed,
        }
    }

    pub(super) fn passed(&self, id: &QueueEntryId) {
        lock(&self.0).remove(id);
    }

    pub(super) fn keep_claimed(&self, claimed: &HashSet<QueueEntryId>) {
        lock(&self.0).retain(|id, _| claimed.contains(id));
    }
}

#[cfg(test)]
mod tests;
