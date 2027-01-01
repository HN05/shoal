use anyhow::Result;

use shoal_forge_types::transport::backend::SignIn;
use shoal_protocol::agents::GitCredential;

use super::ForgeAccess;
use crate::{
    callers::{Caller, Requester},
    config::forges::Whose,
    model::Actor,
};

impl ForgeAccess {
    pub async fn agent_git_credential(
        &self,
        caller: &Caller,
        host: &str,
    ) -> Result<Option<GitCredential>> {
        let config = self.config.current();
        let forges = &config.machine.forges;
        let agent = caller.actor() == Actor::Agent;
        let Some(host) = forges.agent_token_host(host).filter(|_| agent) else {
            return Ok(None);
        };
        let username = self.host_type(host, "https").await?.git_username();
        let logins = forges.logins(Whose::Agent, self.config.values());
        Ok(logins.token(host).await?.map(|password| GitCredential {
            username: username.to_owned(),
            password: password.to_owned(),
        }))
    }
}

#[cfg(test)]
mod tests;
