//! The scope tokens of the chats a test records.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;

use super::Recorded;
use crate::daemon::ScopeRecords;

impl ScopeRecords for Recorded {
    fn agent_token(&self, _: &Connection, id: &SpaceId) -> Result<Option<ScopeToken>> {
        Ok(self.chat_tokens.lock().unwrap().get(id).cloned())
    }
}
