//! The scope tokens of spaces' agents.
use shoal_agents::daemon::ScopeRecords;

use super::AgentRecords;
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;

impl ScopeRecords for AgentRecords {
    fn agent_token(&self, db: &Connection, id: &SpaceId) -> Result<Option<ScopeToken>> {
        shoal_coordination::scope::tokens::agent_token(db, id)
    }
}
