//! The daemon's side of the merge queue: each round reads a repository's
//! queue from the forge, asks the decision for the next step and carries it
//! out, until the decision waits. See
//! [the driver](../../../../docs/design/links.md#the-driver).
mod candidates;
mod observe;

use std::path::Path;

use anyhow::{Context, Result};
use shoal_core::config::resolve::Effective;
use shoal_daemon_base::{callers::Caller, log};
use shoal_forge::transport::account::Account;
use shoal_forge_types::{ForgeRepo, items::item::Current};
use shoal_git::default_branch::{self, DefaultBranchLookup};
use shoal_protocol::model::Repository;
use shoal_refs::{BranchName, CommitId};

use crate::{
    Links,
    daemon::Daemon,
    merge_queue::{committed::fetched_settings, queued::queued_prs, snapshot::Settings},
    merge_review::pull_owner,
};

/// One repository's queue, as one round reads it.
pub(crate) struct Round<'a> {
    daemon: &'a dyn Daemon,
    repository: &'a Repository,
    repository_settings: &'a Effective,
    forge: &'a ForgeRepo,
    account: &'a Account,
    checkout: &'a Path,
    remote: &'a str,
    default_branch: &'a BranchName,
    label: &'a str,
    settings: &'a Settings,
}

impl Links {
    pub async fn drive_merge_queues(&self, daemon: &dyn Daemon) {
        let repositories = match daemon.repositories().repositories().await {
            Ok(repositories) => repositories,
            Err(error) => return log!("merge queues: {error:#}"),
        };
        for repository in repositories {
            if let Err(error) = self.drive_merge_queue(daemon, &repository).await {
                log!("merge queue of {}: {error:#}", repository.display_name());
            }
        }
    }

    async fn drive_merge_queue(&self, daemon: &dyn Daemon, repository: &Repository) -> Result<()> {
        let Some(queue) = fetched_settings(&repository.path).await? else {
            return Ok(());
        };
        let forge = self.forges.checkout_forge(repository).await?;
        let account = self.forges.user_account();
        let remote = default_branch::locate(&repository.path, DefaultBranchLookup::Cached)
            .await?
            .remote
            .context("the repository has no remote")?;
        let settings = daemon
            .settings()
            .repository_settings(&repository.id)
            .await?;
        let round = Round {
            daemon,
            repository,
            repository_settings: &settings,
            forge: &forge,
            account: &account,
            checkout: &repository.path,
            remote: &remote,
            default_branch: &queue.default_branch,
            label: &queue.label,
            settings: &queue.settings,
        };
        round.drive().await
    }
}

impl Round<'_> {
    async fn drive(&self) -> Result<()> {
        let queued = queued_prs(self.forge, self.account, self.label).await?;
        let mut observed = self.observe(&queued).await?;
        let step = self.next_step(&mut observed).await?;
        log!("merge queue of {}: next {step:?}", self.forge.path);
        Ok(())
    }

    /// Whether the gates `shoal merge` applies to the user hold at `head`.
    async fn gates_hold(&self, pull: &Current, head: &CommitId) -> bool {
        let reviews = self.daemon.reviews();
        if !reviews.merge_review_required(self.repository_settings, Caller::root()) {
            return true;
        }
        let url = &pull.item.url;
        let branch = pull.local_head_branch(self.forge);
        let owner = pull_owner(self.daemon, Some(&self.repository.id), url, branch.as_ref());
        let owner = match owner.await {
            Ok(Some(owner)) => Some(owner),
            Ok(None) => reviews.pull_reviewer(url).await.ok().flatten(),
            Err(_) => None,
        };
        match owner {
            Some(owner) => reviews.require_merge_review(&owner, head).await.is_ok(),
            None => false,
        }
    }
}
