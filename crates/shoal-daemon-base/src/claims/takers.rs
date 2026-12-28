//! The units of work that took this run's claims, so that a wait for one
//! names its holder.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use shoal_protocol::profile::Activity;
use shoal_protocol::running_units::UnitName;

use super::ClaimId;

#[derive(Clone, Default)]
pub(super) struct Takers(Arc<Mutex<BTreeMap<ClaimId, UnitName>>>);

/// Names the unit that took a claim until the claim drops.
pub(super) struct Taker {
    claim: ClaimId,
    among: Takers,
}

impl Drop for Taker {
    fn drop(&mut self) {
        self.among.names().remove(&self.claim);
    }
}

impl Takers {
    fn names(&self) -> MutexGuard<'_, BTreeMap<ClaimId, UnitName>> {
        // Each change is complete before the lock goes.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Name the current unit as the taker of `claim`, none outside a unit.
    pub(super) fn add_current(&self, claim: ClaimId) -> Option<Taker> {
        let unit = Activity::of_unit()?;
        self.names().insert(claim, UnitName::from(&unit));
        Some(Taker {
            claim,
            among: self.clone(),
        })
    }

    pub(super) fn of(&self, claims: impl IntoIterator<Item = ClaimId>) -> Vec<UnitName> {
        let names = self.names();
        (claims.into_iter())
            .filter_map(|claim| names.get(&claim).cloned())
            .collect()
    }
}
