//! The usage records the agents write in their transactions.
use shoal_agents::daemon::UsageRecords;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::agent::Agent;
use shoal_store::Write;

use super::records::AgentRecords;

impl UsageRecords for AgentRecords {
    fn account_reported(
        &self,
        tx: &Write<'_>,
        space: &SpaceId,
        execution: &ExecutionId,
        account: Option<shoal_protocol::usage::Account>,
    ) {
        shoal_usage::record_account(tx, space, execution, account);
    }

    fn session_reported(
        &self,
        tx: &Write<'_>,
        reported: (&SpaceId, &AgentSessionId),
        ran: (&Agent, &ExecutionId),
    ) {
        shoal_usage::record_report(tx, reported, ran);
    }

    fn agent_ended(
        &self,
        tx: &Write<'_>,
        ended: (&SpaceId, &AgentSessionId),
        ran: (&Agent, &ExecutionId),
    ) {
        shoal_usage::record_end(tx, ended, ran);
    }
}
