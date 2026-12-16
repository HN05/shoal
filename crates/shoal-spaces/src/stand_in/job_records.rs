//! The records of CI jobs, for the tests that claim none or name the spaces
//! claimed jobs run in.
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use shoal_ids::space_ids::SpaceId;
use shoal_store::{State, Write};

use crate::daemon::JobRecords;

/// No job runs in any space.
pub(crate) struct Unclaimed;

impl JobRecords for Unclaimed {
    fn forget_claim(&self, _: &Write<'_>, _: &SpaceId) {}

    fn claimed_spaces(&self, _: &State) -> HashSet<SpaceId> {
        HashSet::new()
    }
}

/// Claimed jobs run in the spaces it holds.
#[derive(Clone, Default)]
pub(crate) struct Claimed(pub(crate) Arc<Mutex<HashSet<SpaceId>>>);

impl JobRecords for Claimed {
    fn forget_claim(&self, _: &Write<'_>, id: &SpaceId) {
        self.0.lock().unwrap().remove(id);
    }

    fn claimed_spaces(&self, _: &State) -> HashSet<SpaceId> {
        self.0.lock().unwrap().clone()
    }
}
