//! The scope tokens of the chats a test records.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;

use shoal_store::State;

use super::Recorded;
use crate::daemon::ScopeRecords;

impl ScopeRecords for Recorded {
    fn agent_token(&self, _: &State, id: &SpaceId) -> Option<ScopeToken> {
        self.chat_tokens.lock().unwrap().get(id).cloned()
    }
}
