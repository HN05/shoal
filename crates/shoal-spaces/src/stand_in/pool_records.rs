//! The records of pooled claims, for the tests on a machine in no hub.
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use crate::daemon::PoolRecords;

/// A machine that claims no start from a hub's pool.
pub(crate) struct Unclaimed;

impl PoolRecords for Unclaimed {
    fn claimed_space_unsettled(&self, _: &State, _: &SpaceId) -> bool {
        false
    }
}

/// A machine whose claim of each pooled start a crash cut off before its
/// launch was queued, which a recording run again replaces.
pub(crate) struct Unsettled;

impl PoolRecords for Unsettled {
    fn claimed_space_unsettled(&self, _: &State, _: &SpaceId) -> bool {
        true
    }
}
