//! Scope tokens. An execution's own token, which the executions table keeps
//! for its wrapper's reattachment, acts for it only while the wrapper is
//! connected.
use super::Caller;
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Write;
use shoal_store::records::Json;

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
        // An operation keeps its starter's grant, which a grant's command
        // holds too: the reach either took may have been revoked since.
        let granted = (self.operations.caller(token)).or_else(|| self.grants.caller(token));
        if let Some(caller) = granted {
            return Ok(Some(self.honoring_reach(daemon, caller).await?));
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

shoal_store::stored_record! {
    /// Whether a scope token is the one its chat's agent carries.
    ScopeRecord(StoredScope) in space_scopes.record;
    schema = crate::SCHEMA;
    samples = vec![StoredScope { agent: false }, StoredScope { agent: true }];
}

/// What a scope token's row keeps beside its token and space.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredScope {
    agent: bool,
}

fn insert(db: &Write<'_>, id: &SpaceId, token: &ScopeToken, agent: bool) -> Result<()> {
    db.execute(
        "INSERT INTO space_scopes(token,space_id,record) VALUES (?1,?2,?3)",
        params![token, id, Json::<ScopeRecord>::new(StoredScope { agent })],
    )?;
    Ok(())
}

/// The tokens of the space `id`, each with whether its chat's agent
/// carries it.
fn tokens(db: &Connection, id: &SpaceId) -> Result<Vec<(ScopeToken, bool)>> {
    Ok(db
        .prepare("SELECT token,record FROM space_scopes WHERE space_id=?1")?
        .query_map([id], |row| {
            let StoredScope { agent } = row.get::<_, Json<ScopeRecord>>(1)?.into_inner();
            Ok((row.get(0)?, agent))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The tokens of `tokens` that `agent` says whose they are: the agent's
/// own when true, else those the space issued.
fn carried_by(tokens: Vec<(ScopeToken, bool)>, agent: bool) -> impl Iterator<Item = ScopeToken> {
    (tokens.into_iter()).filter_map(move |(token, by_agent)| (by_agent == agent).then_some(token))
}

/// Revoke `token`, among those `agent` names of the space `id`; whether it
/// was one of them.
fn revoke_carried(db: &Write<'_>, id: &SpaceId, token: &ScopeToken, agent: bool) -> Result<bool> {
    let held = carried_by(tokens(db, id)?, agent).any(|held| &held == token);
    if held {
        db.execute("DELETE FROM space_scopes WHERE token=?1", [token])?;
    }
    Ok(held)
}

/// Revoke the token `token` the space `id` issued, returning whether it
/// issued it; its chat's agent keeps its own.
pub fn revoke(db: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<bool> {
    revoke_carried(db, id, token, false)
}

/// Revoke `token`, which the agent of the chat that became the space `id`
/// carried.
pub fn revoke_agent(db: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<()> {
    revoke_carried(db, id, token, true)?;
    Ok(())
}

/// Revoke the tokens the space `id` issued, keeping its agent's.
pub fn revoke_issued(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    for token in carried_by(tokens(db, id)?, false) {
        db.execute("DELETE FROM space_scopes WHERE token=?1", [token])?;
    }
    Ok(())
}

/// Revoke every token of the space `id`.
pub fn clear(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute("DELETE FROM space_scopes WHERE space_id=?1", [id])?;
    Ok(())
}

/// The token the agent of the chat `id` carries.
pub fn agent_token(db: &Connection, id: &SpaceId) -> Result<Option<ScopeToken>> {
    Ok(carried_by(tokens(db, id)?, true).next())
}

#[cfg(test)]
mod tests;
