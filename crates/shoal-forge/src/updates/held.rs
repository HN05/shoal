//! Holding back passing CI checks while other checks on the PR's head are
//! pending, so that its agent wakes when a check fails or every check has
//! passed.
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use crate::updates::Snapshot;
use shoal_forge_types::updates::Update;

/// The passing checks of a head commit that are not delivered yet.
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

    /// The updates of `observed` to deliver now that `snapshot` is seen.
    /// Passing checks are held while another check on the head is pending;
    /// a failed check, or the last pending one finishing, delivers the passes
    /// held for that head with it. A new head drops the previous head's.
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
