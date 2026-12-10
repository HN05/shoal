//! The usage of agents' sessions, which the tests of agents leave
//! unrecorded.
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};

use super::Recorded;
use crate::daemon::Usage;

impl Usage for Recorded {
    fn record_turn(&self, _: &SpaceId, _: Option<&ExecutionId>) {}

    fn record_exit(&self, _: &SpaceId, _: &ExecutionId) {}
}
