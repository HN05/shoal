//! The worktree config the settings rejected, for the tests that rejected
//! none.
use shoal_ids::space_ids::SpaceId;

use crate::daemon::ConfigRejections;

/// Settings that rejected no worktree config.
pub(crate) struct Unrejected;

impl ConfigRejections for Unrejected {
    fn forget_rejected_config(&self, _: &SpaceId) {}
}
