use anyhow::Result;
use serde_json::Value;
use shoal_daemon_base::{
    callers::{Caller, Requester},
    permitted_actions::Action,
};
use shoal_forge::{download::DownloadRequests, raw::RawRequests, transport::account::Account};
use shoal_forge_types::{
    ForgeRepo,
    download::Download,
    raw::{HttpMethod, RawRequest},
};
use shoal_protocol::{config::permissions::PermissionKey, protocol::RepoTarget};

use crate::{Links, daemon::Daemon, place::Access};

impl Links {
    pub async fn forge_api(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        request: &RawRequest,
        caller: &Caller,
    ) -> Result<Value> {
        let write = (request.method != HttpMethod::Get).then_some(request);
        let (forge, account) = self.api_forge(daemon, target, write, caller).await?;
        forge.raw(&account, request).await
    }

    pub async fn forge_download(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        url: &str,
        caller: &Caller,
    ) -> Result<Download> {
        let (forge, account) = self.api_forge(daemon, target, None, caller).await?;
        forge.download(&account, url).await
    }

    async fn api_forge(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        write: Option<&RawRequest>,
        caller: &Caller,
    ) -> Result<(ForgeRepo, Account)> {
        let access = match write {
            Some(_) => Access::Change,
            None => Access::Read,
        };
        let target = self
            .forge_target(daemon, target, None, access, caller)
            .await?;
        if let (Some(write), Some(place)) = (write, target.own_place()) {
            let repository = Some(place.repository_id().clone());
            let action = Action::request(PermissionKey::ApiWrites, write, repository);
            daemon
                .permissions()
                .authorize_action(caller, action)
                .await?;
        }
        Ok((target.into_forge()?, self.forges.account(caller.actor())))
    }
}

#[cfg(test)]
mod tests;
