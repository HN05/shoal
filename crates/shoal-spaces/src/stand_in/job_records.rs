//! The records of CI jobs, for the tests that claim none.
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::daemon::JobRecords;

/// No job runs in any space.
pub(crate) struct Unclaimed;

impl JobRecords for Unclaimed {
    fn forget_claim(&self, _: &Write<'_>, _: &SpaceId) {}
}
