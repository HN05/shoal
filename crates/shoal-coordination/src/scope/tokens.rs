//! An execution's own token, which the executions table keeps for its
//! wrapper's reattachment, acts for it only while the wrapper is connected.
use super::Caller;
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::watches::Interest;
use shoal_store::{Key, State, Write};

impl Coordination {
    /// The change of `token`'s stored scope, whose revocation ends what
    /// [`Self::still_scoped`] allows.
    pub fn scope_interest(&self, token: &ScopeToken) -> Interest {
        Interest::one::<ScopeKind>(key(token))
    }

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
    pub(crate) ScopeKind(StoredScope) kind space_scopes {
        const REFERENCES: &'static [Reference<StoredScope>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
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

const BY_SPACE: Index<StoredScope> = Index {
    name: "by_space",
    key: |scope| Some(Key::new(scope.space_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredScope {
    token: ScopeToken,
    space_id: SpaceId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    agent: bool,
}

/// The key never holds the token.
fn key(token: &ScopeToken) -> Key {
    Key::new(token.digest())
}

fn space(state: &State, token: &ScopeToken) -> Option<SpaceId> {
    let scope = state.get::<ScopeKind>(&key(token))?;
    Some(scope.space_id.clone())
}

pub fn issue(tx: &Write<'_>, id: &SpaceId) -> Result<ScopeToken> {
    let token = ScopeToken::generate();
    insert(tx, id, &token, false);
    Ok(token)
}

pub fn issue_agent(tx: &Write<'_>, id: &SpaceId) -> Result<ScopeToken> {
    let token = ScopeToken::generate();
    record_agent(tx, id, &token)?;
    Ok(token)
}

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

fn tokens(state: &State, id: &SpaceId) -> Vec<(ScopeToken, bool)> {
    (state.find::<ScopeKind>(&BY_SPACE, &Key::new(id.as_str())))
        .map(|scope| (scope.token.clone(), scope.agent))
        .collect()
}

fn carried_by(tokens: Vec<(ScopeToken, bool)>, agent: bool) -> impl Iterator<Item = ScopeToken> {
    (tokens.into_iter()).filter_map(move |(token, by_agent)| (by_agent == agent).then_some(token))
}

fn revoke_carried(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken, agent: bool) -> bool {
    let held = carried_by(tokens(&tx.state(), id), agent).any(|held| &held == token);
    if held {
        tx.remove(&ScopeWriter::new(), &key(token));
    }
    held
}

pub fn revoke(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<bool> {
    Ok(revoke_carried(tx, id, token, false))
}

pub fn revoke_agent(tx: &Write<'_>, id: &SpaceId, token: &ScopeToken) -> Result<()> {
    revoke_carried(tx, id, token, true);
    Ok(())
}

pub fn revoke_issued(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for token in carried_by(tokens(&tx.state(), id), false) {
        tx.remove(&ScopeWriter::new(), &key(&token));
    }
    Ok(())
}

pub fn clear(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for (token, _) in tokens(&tx.state(), id) {
        tx.remove(&ScopeWriter::new(), &key(&token));
    }
    Ok(())
}

pub fn agent_token(state: &State, id: &SpaceId) -> Option<ScopeToken> {
    carried_by(tokens(state, id), true).next()
}

#[cfg(test)]
mod tests;
