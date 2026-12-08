//! The scope tokens of spaces' agents.
use shoal_agents::daemon::ScopeRecords;

use super::AgentRecords;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::State;

impl ScopeRecords for AgentRecords {
    fn agent_token(&self, state: &State, id: &SpaceId) -> Option<ScopeToken> {
        shoal_coordination::scope::tokens::agent_token(state, id)
    }
}
