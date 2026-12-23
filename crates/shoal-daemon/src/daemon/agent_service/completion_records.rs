//! The completions the agents withdraw in their own transactions, through
//! the spaces' writers and records.
use std::sync::Arc;

use anyhow::Result;
use shoal_agents::daemon::CompletionRecords;
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_protocol::model::Space;
use shoal_store::Write;

pub(crate) struct AgentCompletions(pub(crate) Arc<dyn shoal_spaces::daemon::Records>);

impl CompletionRecords for AgentCompletions {
    fn reopen_for_resume(&self, tx: &Write<'_>, space: &Space) -> Result<ForeignFollowUps> {
        let reopened = shoal_spaces::spaces::done::reopen_for_resume(tx, &*self.0, space)?;
        Ok(ForeignFollowUps::new(reopened))
    }
}
