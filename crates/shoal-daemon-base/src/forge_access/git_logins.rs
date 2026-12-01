//! The agent account's logins for Git over HTTPS, which the Git credential
//! helper of an agent launch asks for.
use anyhow::Result;

use shoal_forge::transport::backend::SignIn;
use shoal_protocol::agents::GitCredential;

use super::ForgeAccess;
use crate::{
    callers::{Caller, Requester},
    config::forges::Whose,
    model::Actor,
};

impl ForgeAccess {
    /// The agent token `[machine.forges]` sets for `host`, as Git names it,
    /// with the username its forge takes from Git, for a scoped `caller`:
    /// only Shoal's agents and the pushes it runs act as the agent account.
    /// None for the user's own processes or a host without one. The token
    /// is read from the current configuration on each request.
    pub async fn agent_git_credential(
        &self,
        caller: Option<&Caller>,
        host: &str,
    ) -> Result<Option<GitCredential>> {
        let config = self.config.current();
        let forges = &config.machine.forges;
        let agent = caller.actor() == Actor::Agent;
        let Some(host) = forges.agent_token_host(host).filter(|_| agent) else {
            return Ok(None);
        };
        let username = self.host_type(host, "https").await?.kind().git_username();
        let logins = forges.logins(Whose::Agent, self.config.values());
        Ok(logins.token(host).await?.map(|password| GitCredential {
            username: username.to_owned(),
            password: password.to_owned(),
        }))
    }
}

#[cfg(test)]
mod tests;
