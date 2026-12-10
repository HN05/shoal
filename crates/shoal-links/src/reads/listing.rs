//! Listing and reading the issues and PRs of a repository.
use anyhow::Result;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::items::{item::ItemRequests, list::ListRequests};
use shoal_forge_types::items::{item::Item, link::ItemKind, list::Search};
use shoal_protocol::protocol::RepoTarget;

use crate::{Links, daemon::Daemon};

impl Links {
    /// Issues or PRs that `search` matches in the `target` repository, read
    /// as the agent account for a scoped `caller` and as the user's own
    /// logins for the user.
    pub async fn list_items(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        kind: ItemKind,
        search: &Search,
        caller: &Caller,
    ) -> Result<Vec<Item>> {
        let forge = self.read_forge(daemon, target, caller).await?;
        forge
            .list(&self.forges.account(caller.actor()), kind, search)
            .await
    }

    /// The issue or PR of `kind` numbered `number` in the `target`
    /// repository, as its forge reports it now, read as `caller` lists
    /// them.
    pub async fn read_item(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        kind: ItemKind,
        number: u64,
        caller: &Caller,
    ) -> Result<Item> {
        let forge = self.read_forge(daemon, target, caller).await?;
        let account = self.forges.account(caller.actor());
        Ok(forge.read(&account, kind, number).await?.item)
    }
}
