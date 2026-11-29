//! Scope tokens. An execution's own token, which the executions table keeps
//! for its wrapper's reattachment, acts for it only while the wrapper is
//! connected.
use super::Caller;
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Write;

impl Coordination {
    /// Whether the scope token a long-lived request came with, if any,
    /// still acts for a caller, as one another machine vouches for does
    /// while its request runs here; one that no longer does ends the
    /// request.
    pub async fn still_scoped(
        &self,
        daemon: &dyn Daemon,
        token: Option<&ScopeToken>,
    ) -> Result<bool> {
        let Some(token) = token else {
            return Ok(true);
        };
        if daemon.hub().vouched_caller(token).is_some() {
            return Ok(true);
        }
        Ok(self.caller(daemon, token).await?.is_some())
    }

    /// The caller `token` acts for: a connected execution, an operation, a
    /// grant's command, or the space that issued it.
    pub async fn caller(&self, daemon: &dyn Daemon, token: &ScopeToken) -> Result<Option<Caller>> {
        if let Some(caller) = daemon.callers().execution_caller(token).await {
            return Ok(Some(caller));
        }
        if let Some(caller) = self.operations.caller(token) {
            return Ok(Some(caller));
        }
        if let Some(caller) = self.grants.caller(token) {
            return Ok(Some(caller));
        }
        let token = token.to_owned();
        let space = self.store.read(move |db| space(db, &token)).await?;
        Ok(space.map(Caller::of_space))
    }
}

/// The space that issued `token`.
fn space(db: &Connection, token: &ScopeToken) -> Result<Option<SpaceId>> {
    Ok(db
        .query_row(
            "SELECT space_id FROM space_scopes WHERE token=?1",
            [token],
            |row| row.get(0),
        )
        .optional()?)
}

/// Issue a new token that acts for the space `id` until revoked.
pub fn issue(db: &Write<'_>, id: &SpaceId) -> Result<ScopeToken> {
    let token = ScopeToken::generate();
    insert(db, id, &token, false)?;
    Ok(token)
}

/// Issue the token the agent of the chat `id` carries, which lasts as long
/// as the chat.
pub fn issue_agent(db: &Write<'_>, id: &SpaceId) -> Result<ScopeToken> {
    let token = ScopeToken::generate();
    record_agent(db, id, &token)?;
    Ok(token)
}

/// Let `token` act for the agent of the chat `id`.
pub fn record_agent(db: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<()> {
    insert(db, id, token, true)
}

fn insert(db: &Write<'_>, id: &SpaceId, token: &ScopeToken, agent: bool) -> Result<()> {
    db.execute(
        "INSERT INTO space_scopes(token,space_id,agent) VALUES (?1,?2,?3)",
        params![token, id, agent],
    )?;
    Ok(())
}

/// Revoke the token `token` the space `id` issued, returning whether it
/// issued it; its chat's agent keeps its own.
pub fn revoke(db: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<bool> {
    let deleted = db.execute(
        "DELETE FROM space_scopes WHERE space_id=?1 AND token=?2 AND NOT agent",
        params![id, token],
    )?;
    Ok(deleted == 1)
}

/// Revoke `token`, which the agent of the chat that became the space `id`
/// carried.
pub fn revoke_agent(db: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<()> {
    db.execute(
        "DELETE FROM space_scopes WHERE space_id=?1 AND token=?2 AND agent",
        params![id, token],
    )?;
    Ok(())
}

/// Revoke the tokens the space `id` issued, keeping its agent's.
pub fn revoke_issued(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute(
        "DELETE FROM space_scopes WHERE space_id=?1 AND NOT agent",
        [id],
    )?;
    Ok(())
}

/// Revoke every token of the space `id`.
pub fn clear(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute("DELETE FROM space_scopes WHERE space_id=?1", [id])?;
    Ok(())
}

/// The token the agent of the chat `id` carries.
pub fn agent_token(db: &Connection, id: &SpaceId) -> Result<Option<ScopeToken>> {
    Ok(db
        .query_row(
            "SELECT token FROM space_scopes WHERE space_id=?1 AND agent",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}
