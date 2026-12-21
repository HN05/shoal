use shoal_ids::space_ids::SpaceId;

use crate::daemon::ConfigRejections;

pub(crate) struct Unrejected;

impl ConfigRejections for Unrejected {
    fn forget_rejected_config(&self, _: &SpaceId) {}
}
