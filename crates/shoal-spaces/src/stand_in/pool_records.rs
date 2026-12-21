use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

use crate::daemon::PoolRecords;

pub(crate) struct Unclaimed;

impl PoolRecords for Unclaimed {
    fn claimed_space_unsettled(&self, _: &State, _: &SpaceId) -> bool {
        false
    }
}

pub(crate) struct Unsettled;

impl PoolRecords for Unsettled {
    fn claimed_space_unsettled(&self, _: &State, _: &SpaceId) -> bool {
        true
    }
}
