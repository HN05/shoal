use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use crate::updates::Snapshot;
use shoal_forge_types::updates::Update;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub(super) struct HeldPasses {
    #[serde(with = "super::commits")]
    #[schemars(with = "String")]
    head: Option<CommitId>,
    updates: Vec<Update>,
}

impl HeldPasses {
    pub(super) fn is_empty(&self) -> bool {
        self.updates.is_empty()
    }

    /// Passing checks are held while another check on the head is pending, so
    /// the agent wakes when a check fails or every check has passed.
    pub(super) fn deliver(&mut self, snapshot: &Snapshot, observed: Vec<Update>) -> Vec<Update> {
        if self.head.as_ref() != snapshot.head() {
            self.head = snapshot.head().cloned();
            self.updates.clear();
        }
        let failed = observed.iter().any(|update| {
            update
                .check
                .as_ref()
                .is_some_and(|check| !check.result.passed())
        });
        if failed || !snapshot.checks_pending() {
            let mut delivered = std::mem::take(&mut self.updates);
            delivered.extend(observed);
            return delivered;
        }
        let (passes, delivered) = observed.into_iter().partition::<Vec<_>, _>(|update| {
            update
                .check
                .as_ref()
                .is_some_and(|check| check.result.passed())
        });
        self.updates.extend(passes);
        delivered
    }
}

#[cfg(test)]
mod tests;
