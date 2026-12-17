use anyhow::Result;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::items::{item::ItemRequests, list::ListRequests, sub_issue::SubIssueRequests};
use shoal_forge_types::items::{item::Item, link::ItemKind, list::Search, reference::ItemRef};
use shoal_forge_types::numbers::IssueNumber;
use shoal_protocol::protocol::RepoTarget;

use crate::{Links, daemon::Daemon};

impl Links {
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

    pub async fn sub_issues(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        number: u64,
        caller: &Caller,
    ) -> Result<Vec<ItemRef>> {
        let forge = self.read_forge(daemon, target, caller).await?;
        let account = self.forges.account(caller.actor());
        forge.sub_issues(&account, IssueNumber::new(number)).await
    }

    pub async fn parent_issues(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        number: u64,
        caller: &Caller,
    ) -> Result<Vec<ItemRef>> {
        let forge = self.read_forge(daemon, target, caller).await?;
        let account = self.forges.account(caller.actor());
        forge
            .parent_issues(&account, IssueNumber::new(number))
            .await
    }
}
