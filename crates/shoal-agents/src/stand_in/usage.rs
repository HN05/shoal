//! The usage of agents' sessions, which the tests of agents leave
//! unrecorded but for the turns and ends it is asked to read.
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::time::UnixTime;

use super::Recorded;
use crate::daemon::{Usage, UsageRecords};

impl Usage for Recorded {
    fn record_turn(&self, space: &SpaceId, _: Option<&ExecutionId>, _: UnixTime) {
        let mut read = self
            .turns_read
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        read.push(space.clone());
    }

    fn record_exit(&self, space: &SpaceId) {
        let mut read = self
            .exits_read
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        read.push(space.clone());
    }
}

impl UsageRecords for Recorded {
    fn account_reported(
        &self,
        _: &shoal_store::Write<'_>,
        _: &SpaceId,
        _: &ExecutionId,
        _: Option<shoal_protocol::usage::Account>,
    ) {
    }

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
