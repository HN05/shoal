//! The daemon's side of the merge queue: each round reads a repository's
//! queue from the forge, asks the decision for the next step and carries it
//! out, until the decision waits. See
//! [the driver](../../../../docs/design/links.md#the-driver).
mod batches;
mod candidates;
mod observe;
mod problems;
mod steps;

use std::{path::Path, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use shoal_core::config::resolve::Effective;
use shoal_daemon_base::{callers::Caller, log};
use shoal_forge::{capability::CapabilityRequests, transport::account::Account};
use shoal_forge_types::{ForgeRepo, items::item::Current};
use shoal_git::default_branch::{self, DefaultBranchLookup};
use shoal_protocol::model::Repository;
use shoal_refs::{BranchName, CommitId};

pub(crate) use batches::Batches;
pub(crate) use problems::Problems;
use steps::Taken;

use crate::{
    Links,
    daemon::Daemon,
    merge_queue::{
        CAPABILITIES, committed::fetched_settings, queued::queued_prs, snapshot::Settings,
        step::Step,
    },
    merge_review::pull_owner,
};

/// The time between rounds over every repository's queue.
const ROUND_INTERVAL: Duration = Duration::from_secs(30);

/// Steps one round takes before it reads the next round's settings.
const STEPS_PER_ROUND: usize = 20;

pub async fn run(links: Arc<Links>, daemon: Arc<dyn Daemon>) {
    let mut interval = tokio::time::interval(ROUND_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        let driven = links.drive_merge_queues(&*daemon);
        links.slow_record.pass("merge queues", driven).await;
    }
}

/// What a round did with a repository's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Drive {
    Off,
    Driven,
    Stopped(String),
}

/// One repository's queue, as one round reads and changes it.
pub(crate) struct Round<'a> {
    daemon: &'a dyn Daemon,
    batches: &'a Batches,
    repository: &'a Repository,
    repository_settings: &'a Effective,
    forge: &'a ForgeRepo,
    account: &'a Account,
    checkout: &'a Path,
    remote: &'a str,
    default_branch: &'a BranchName,
    label: &'a str,
    settings: &'a Settings,
    inherited: &'a shoal_core::env::Environment,
}

impl Links {
    pub async fn drive_merge_queues(&self, daemon: &dyn Daemon) {
        let repositories = match daemon.repositories().repositories().await {
            Ok(repositories) => repositories,
            Err(error) => return log!("merge queues: {error:#}"),
        };
        for repository in repositories {
            let drive = self.drive_merge_queue(daemon, &repository).await;
            self.merge_queue_batches.settle(&repository.id, &drive);
            self.merge_queue_problems
                .report(daemon, &repository, drive)
                .await;
        }
    }

    async fn drive_merge_queue(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
    ) -> Result<Drive> {
        let Some(queue) = fetched_settings(&repository.path).await? else {
            return Ok(Drive::Off);
        };
        let forge = self.forges.checkout_forge(repository).await?;
        let account = self.forges.user_account();
        let standing = Standing {
            in_network: daemon.hub().in_network().await,
            login: account.has_login(&forge),
            host: &forge.host,
            missing: (CAPABILITIES.iter())
                .find_map(|&capability| forge.require(capability).err())
                .map(|error| error.to_string()),
        };
        if let Some(reason) = stop_reason(&standing) {
            return Ok(Drive::Stopped(reason));
        }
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
            batches: &self.merge_queue_batches,
            repository,
            repository_settings: &settings,
            forge: &forge,
            account: &account,
            checkout: &repository.path,
            remote: &remote,
            default_branch: &queue.default_branch,
            label: &queue.label,
            settings: &queue.settings,
            inherited: self.config.inherited(),
        };
        round.drive().await
    }
}

/// What decides whether this machine may drive a repository's queue.
struct Standing<'a> {
    in_network: bool,
    /// Whether this machine holds the user's login for the forge.
    login: bool,
    host: &'a str,
    /// Why the forge lacks a capability the queue needs.
    missing: Option<String>,
}

/// Why this machine drives no queue, if it does not. Two machines of a
/// network would drive one queue without a rank, so that reason goes first.
fn stop_reason(standing: &Standing<'_>) -> Option<String> {
    if standing.in_network {
        return Some(
            "this machine belongs to a network, and until machines rank who drives a queue, \
             only a machine outside any network drives one"
                .to_owned(),
        );
    }
    if !standing.login {
        return Some(format!(
            "this machine has no login of the user's for {}",
            standing.host
        ));
    }
    standing.missing.clone()
}

impl Round<'_> {
    async fn drive(&self) -> Result<Drive> {
        for _ in 0..STEPS_PER_ROUND {
            let queued = queued_prs(self.forge, self.account, self.label).await?;
            let mut observed = self.observe(&queued).await?;
            let step = self.next_step(&mut observed).await?;
            (self.batches).observe(&self.repository.id, &observed.snapshot);
            if step == Step::Wait {
                break;
            }
            let taken = self.take(&step, &observed).await;
            let taken = taken.with_context(|| format!("take the merge queue's step {step:?}"))?;
            if let Taken::Refused(reason) = taken {
                return Ok(Drive::Stopped(reason));
            }
        }
        Ok(Drive::Driven)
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

#[cfg(test)]
mod tests;
