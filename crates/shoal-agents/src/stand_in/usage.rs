//! The usage of agents' sessions, which the tests of agents leave
//! unrecorded.
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::time::UnixTime;

use super::Recorded;
use crate::daemon::Usage;

impl Usage for Recorded {
    fn record_turn(&self, _: &SpaceId, _: Option<&ExecutionId>, _: UnixTime) {}

    fn record_exit(
        &self,
        _: &SpaceId,
        _: &ExecutionId,
        _: Option<(&shoal_protocol::agent::Agent, &AgentSessionId)>,
    ) {
    }
}
