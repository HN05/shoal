//! The usage of agents' sessions, which the tests of agents leave
//! unrecorded, and the ends of agents it would read.
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::time::UnixTime;

use super::Recorded;
use crate::daemon::{Usage, UsageRecords};

impl Usage for Recorded {
    fn record_turn(&self, _: &SpaceId, _: Option<&ExecutionId>, _: UnixTime) {}

    fn record_exit(&self, _: &SpaceId) {}
}

impl UsageRecords for Recorded {
    fn session_reported(
        &self,
        _: &shoal_store::Write<'_>,
        _: (&SpaceId, &AgentSessionId),
        _: (&shoal_protocol::agent::Agent, &ExecutionId),
    ) {
    }

    fn agent_ended(
        &self,
        _: &shoal_store::Write<'_>,
        _: (&SpaceId, &AgentSessionId),
        _: (&shoal_protocol::agent::Agent, &ExecutionId),
    ) {
    }
}
