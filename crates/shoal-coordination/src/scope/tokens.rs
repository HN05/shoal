//! Scope tokens. An execution's own token, which the executions table keeps
//! for its wrapper's reattachment, acts for it only while the wrapper is
//! connected.
use super::Caller;
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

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
        let space = space(&self.store.state(), token);
        Ok(space.map(Caller::of_space))
    }
}

shoal_store::stored_record! {
    /// A scope token, which acts for the space that issued it until
    /// revoked, and goes with the space.
    pub(crate) ScopeKind(StoredScope) kind space_scopes {
        const REFERENCES: &'static [Reference<StoredScope>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |scope| Some(Key::new(scope.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredScope>] = &[BY_SPACE];

        fn key(scope: &StoredScope) -> Key {
            key(&scope.token)
        }

        fn space(scope: &StoredScope) -> Option<SpaceId> {
            Some(scope.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ScopeWriter;
    samples = vec![
        StoredScope { token: "issued".into(), space_id: "work".into(), agent: false },
        StoredScope { token: "carried".into(), space_id: "work".into(), agent: true },
    ];
}

/// The tokens each space issued.
const BY_SPACE: Index<StoredScope> = Index {
    name: "by_space",
    key: |scope| Some(Key::new(scope.space_id.as_str())),
};

/// A scope token, the space it acts for, and whether it is the one its
/// chat's agent carries.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredScope {
    token: ScopeToken,
    space_id: SpaceId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    agent: bool,
}

/// The key of `token`'s record, which never holds the token.
fn key(token: &ScopeToken) -> Key {
    Key::new(token.digest())
}

/// The space that issued `token`.
fn space(state: &State, token: &ScopeToken) -> Option<SpaceId> {
    let scope = state.get::<ScopeKind>(&key(token))?;
    Some(scope.space_id.clone())
}

/// Issue a new token that acts for the space `id` until revoked.
pub fn issue(tx: &Write<'_>, id: &SpaceId) -> Result<ScopeToken> {
    let token = ScopeToken::generate();
    insert(tx, id, &token, false);
    Ok(token)
}

/// Issue the token the agent of the chat `id` carries, which lasts as long
/// as the chat.
pub fn issue_agent(tx: &Write<'_>, id: &SpaceId) -> Result<ScopeToken> {
    let token = ScopeToken::generate();
    record_agent(tx, id, &token)?;
    Ok(token)
}

/// Let `token` act for the agent of the chat `id`.
pub fn record_agent(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<()> {
    insert(tx, id, token, true);
    Ok(())
}

fn insert(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken, agent: bool) {
    let scope = StoredScope {
        token: token.clone(),
        space_id: id.clone(),
        agent,
    };
    tx.put(&ScopeWriter::new(), scope);
}

/// The tokens of the space `id`, each with whether its chat's agent
/// carries it.
fn tokens(state: &State, id: &SpaceId) -> Vec<(ScopeToken, bool)> {
    (state.find::<ScopeKind>(&BY_SPACE, &Key::new(id.as_str())))
        .map(|scope| (scope.token.clone(), scope.agent))
        .collect()
}

/// The tokens of `tokens` that `agent` says whose they are: the agent's
/// own when true, else those the space issued.
fn carried_by(tokens: Vec<(ScopeToken, bool)>, agent: bool) -> impl Iterator<Item = ScopeToken> {
    (tokens.into_iter()).filter_map(move |(token, by_agent)| (by_agent == agent).then_some(token))
}

/// Revoke `token`, among those `agent` names of the space `id`; whether it
/// was one of them.
fn revoke_carried(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken, agent: bool) -> bool {
    let held = carried_by(tokens(&tx.state(), id), agent).any(|held| &held == token);
    if held {
        tx.remove(&ScopeWriter::new(), &key(token));
    }
    held
}

/// Revoke the token `token` the space `id` issued, returning whether it
/// issued it; its chat's agent keeps its own.
pub fn revoke(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<bool> {
    Ok(revoke_carried(tx, id, token, false))
}

/// Revoke `token`, which the agent of the chat that became the space `id`
/// carried.
pub fn revoke_agent(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<()> {
    revoke_carried(tx, id, token, true);
    Ok(())
}

/// Revoke the tokens the space `id` issued, keeping its agent's.
pub fn revoke_issued(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for token in carried_by(tokens(&tx.state(), id), false) {
        tx.remove(&ScopeWriter::new(), &key(&token));
    }
    Ok(())
}

/// Revoke every token of the space `id`.
pub fn clear(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for (token, _) in tokens(&tx.state(), id) {
        tx.remove(&ScopeWriter::new(), &key(&token));
    }
    Ok(())
}

/// The token the agent of the chat `id` carries.
pub fn agent_token(state: &State, id: &SpaceId) -> Option<ScopeToken> {
    carried_by(tokens(state, id), true).next()
}

#[cfg(test)]
mod tests;
