//! The memory spaces' processes use, which never rises during a call.
use shoal_ids::space_ids::SpaceId;

use super::StandIn;
use crate::daemon::Usage;

impl Usage for StandIn {
    fn rise_after_call(&self, _: &SpaceId) -> Option<u64> {
        None
    }
}
