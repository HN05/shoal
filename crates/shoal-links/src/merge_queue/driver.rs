//! The daemon's side of the merge queue: each round reads a repository's
//! queue from the forge, asks the decision for the next step and carries it
//! out, until the decision waits. See
//! [the driver](../../../../docs/design/links.md#the-driver).
mod absences;
mod batches;
mod candidates;
mod observe;
mod problems;
mod stalls;
mod steps;

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use shoal_core::config::resolve::Effective;
use shoal_daemon_base::{callers::Caller, log, shared_polls::QueueDrivers};
use shoal_forge::{capability::CapabilityRequests, transport::account::Account};
use shoal_forge_types::{ForgeRepo, items::item::Current};
use shoal_git::default_branch::{self, DefaultBranchLookup};
use shoal_protocol::model::Repository;
use shoal_refs::{BranchName, CommitId};

pub(crate) use absences::Absences;
pub(crate) use batches::Batches;
pub(crate) use problems::Problems;
pub(crate) use stalls::Stalls;
use steps::Taken;

use crate::{
    Links,
    daemon::Daemon,
    merge_queue::{
        CAPABILITIES, committed::fetched_settings, queued::queued_prs, rank, snapshot::Settings,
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
        let driven = links.drive_merge_queues(&*daemon, Instant::now());
        links.slow_record.pass("merge queues", driven).await;
    }
}

/// What a round did with a repository's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Drive {
    Off,
    Driven,
    /// Another machine ranks before this one and takes the queue's steps.
    Standby,
    /// This machine cannot drive the queue and leaves it to the machines
    /// that can.
    LeftToOthers,
    Stopped(String),
}

/// One repository's queue, as one round reads and changes it.
pub(crate) struct Round<'a> {
    daemon: &'a dyn Daemon,
    batches: &'a Batches,
    stalls: &'a Stalls,
    /// The repository as the machines that may drive its queue name it.
    key: &'a str,
    rank: Option<&'a QueueDrivers>,
    now: Instant,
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
    /// Drives each repository's queue as a round at `now`, then announces
    /// the queues this machine may drive to the other machines of its
    /// network.
    pub async fn drive_merge_queues(&self, daemon: &dyn Daemon, now: Instant) {
        let repositories = match daemon.repositories().repositories().await {
            Ok(repositories) => repositories,
            Err(error) => return log!("merge queues: {error:#}"),
        };
        let mut drivable = Vec::new();
        for repository in repositories {
            let drive = self
                .drive_merge_queue(daemon, &repository, now, &mut drivable)
                .await;
            self.merge_queue_batches.settle(&repository.id, &drive);
            self.merge_queue_problems
                .report(daemon, &repository, drive)
                .await;
        }
        self.shared_polls.announce_queues(drivable);
    }

    /// Drives the queue of `repository`, adding it to `drivable` when this
    /// machine may drive it.
    async fn drive_merge_queue(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        now: Instant,
        drivable: &mut Vec<String>,
    ) -> Result<Drive> {
        let Some(queue) = fetched_settings(&repository.path).await? else {
            return Ok(Drive::Off);
        };
        let forge = self.forges.checkout_forge(repository).await?;
        let account = self.forges.user_account();
        let key = format!("{}/{}", forge.host, forge.path);
        let rank = self.shared_polls.queue_drivers(&key);
        let standing = Standing {
            login: account.has_login(&forge),
            host: &forge.host,
            missing: (CAPABILITIES.iter())
                .find_map(|&capability| forge.require(capability).err())
                .map(|error| error.to_string()),
            alone_for: self.merge_queue_absences.alone_for(
                &repository.id,
                rank.as_ref()
                    .is_some_and(|rank| (rank.drivers.iter()).any(|machine| *machine != rank.own)),
                now,
            ),
        };
        match role(&standing) {
            Role::Drive => drivable.push(key.clone()),
            Role::LeaveToOthers => return Ok(Drive::LeftToOthers),
            Role::Stop(reason) => return Ok(Drive::Stopped(reason)),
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
            stalls: &self.merge_queue_stalls,
            key: &key,
            rank: rank.as_ref(),
            now,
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
    /// Whether this machine holds the user's login for the forge.
    login: bool,
    host: &'a str,
    /// Why the forge lacks a capability the queue needs.
    missing: Option<String>,
    /// How long no other machine has been announced to drive the queue.
    alone_for: Duration,
}

#[derive(Debug, PartialEq, Eq)]
enum Role {
    /// This machine ranks among the queue's drivers.
    Drive,
    /// This machine cannot drive the queue, which another may drive.
    LeaveToOthers,
    /// No machine drives the queue, for this reason.
    Stop(String),
}

/// A machine without the user's login leaves the queue to the machines
/// that hold it. The user hears of the login only once no other machine
/// has been announced for a grace period, which covers a round before the
/// hub's news and another machine's restart.
fn role(standing: &Standing<'_>) -> Role {
    if let Some(missing) = &standing.missing {
        return Role::Stop(missing.clone());
    }
    match (standing.login, standing.alone_for < rank::GRACE) {
        (true, _) => Role::Drive,
        (false, true) => Role::LeaveToOthers,
        (false, false) => Role::Stop(format!(
            "this machine has no login of the user's for {}",
            standing.host
        )),
    }
}

impl Round<'_> {
    /// Once this machine takes a round's first step, it takes the steps
    /// after it too, until the queue waits.
    async fn drive(&self) -> Result<Drive> {
        for taken in 0..STEPS_PER_ROUND {
            let queued = queued_prs(self.forge, self.account, self.label).await?;
            let mut observed = self.observe(&queued).await?;
            let step = self.next_step(&mut observed).await?;
            (self.batches).observe(&self.repository.id, &observed.snapshot);
            if taken == 0 && !self.takes_turn(&step) {
                return Ok(Drive::Standby);
            }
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

    /// Whether this machine takes `step`, as its rank and the time the queue
    /// has waited for the step decide.
    fn takes_turn(&self, step: &Step) -> bool {
        let waited = (self.stalls).waited(&self.repository.id, step, self.now);
        rank::takes_step(self.key, self.rank, waited)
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
