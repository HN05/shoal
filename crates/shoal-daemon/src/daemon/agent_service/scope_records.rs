//! The scope tokens of spaces' agents.
use shoal_agents::daemon::ScopeRecords;

use super::AgentRecords;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::{State, Write};

impl ScopeRecords for AgentRecords {
    fn agent_token(&self, state: &State, id: &SpaceId) -> Option<ScopeToken> {
        shoal_coordination::scope::tokens::agent_token(state, id)
    }

    fn issue(&self, tx: &Write<'_>, id: &SpaceId) -> Result<ScopeToken> {
        shoal_coordination::scope::tokens::issue(tx, id)
    }

    fn revoke(&self, tx: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<()> {
        shoal_coordination::scope::tokens::revoke(tx, id, token)?;
        Ok(())
    }
}
