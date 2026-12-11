//! Passing over the jobs of a PR whose head moved past their run's commit,
//! and cancelling that run.
use shoal_daemon_base::forge_access::ForgeAccess;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::Result;
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_forge::ci::{
    checks::CheckRequests, run_action::RunActionRequests, runner::RunnerRequests,
};
use shoal_forge_types::{
    ForgeRepo, ci::runner::JobRun, items::reference::ItemRef, numbers::PullNumber,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{alerts::AlertKind, model::QueuedJob, space_names::SpaceName};
use shoal_refs::CommitId;

use crate::{
    Runner,
    daemon::{Daemon, WaitingEntry},
    log,
};

impl Runner {
    /// Whether `run`, of the job of the entry `name`, is for a PR that moved
    /// past its commit, cancelling the run when it is.
    pub async fn cancel_if_superseded(
        &self,
        daemon: &dyn Daemon,
        name: &SpaceName,
        forge: &ForgeRepo,
        run: &JobRun,
    ) -> Result<bool> {
        if !forge
            .run_superseded(&self.forges.user_account(), run)
            .await?
        {
            return Ok(false);
        }
        self.cancel_superseded(daemon, name, forge, &run.url).await;
        Ok(true)
    }

    /// Cancel the runs of `repository_id`'s queued PR jobs whose PR moved
    /// past their commit, and pass the jobs over, and cancel those of the
    /// jobs a poll reported to the hub's pool, which wait there. A PR whose
    /// head cannot be read keeps its jobs queued until the next poll.
    pub async fn pass_over_superseded_jobs(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
        forge: &ForgeRepo,
    ) -> Result<()> {
        let mut waiting = self.waiting_pull_jobs(repository_id).await?;
        let reported = self.jobs.reported.all(repository_id);
        let mut pooled = pooled_pull_jobs(reported, &waiting);
        let numbers: BTreeSet<PullNumber> = waiting.keys().chain(pooled.keys()).copied().collect();
        for number in numbers {
            let Some(head) = waiting_pull_head(&self.forges, forge, number).await else {
                continue;
            };
            let superseded = (waiting.remove(&number).unwrap_or_default().into_iter())
                .filter(|entry| entry.job.run.superseded_by(&head))
                .collect();
            self.pass_over_superseded(daemon, repository_id, forge, superseded)
                .await?;
            let superseded = (pooled.remove(&number).unwrap_or_default().into_iter())
                .filter(|job| job.run.superseded_by(&head))
                .collect();
            self.cancel_superseded_pooled(daemon, forge, superseded)
                .await;
        }
        Ok(())
    }

    /// Cancel the run of each of the superseded jobs `pooled`, which wait in
    /// the hub's pool, once. The forge then lists them no more, so the pool
    /// removes them at the next report.
    async fn cancel_superseded_pooled(
        &self,
        daemon: &dyn Daemon,
        forge: &ForgeRepo,
        pooled: Vec<QueuedJob>,
    ) {
        let mut cancelled = HashSet::new();
        for job in pooled {
            if cancelled.insert(job.run.url.clone()) {
                let name = SpaceName::derive(&job.job.name, "ci");
                (self.cancel_superseded(daemon, &name, forge, &job.run.url)).await;
            }
        }
    }

    /// `repository_id`'s job entries waiting for admission whose runs are
    /// for a PR, by PR.
    async fn waiting_pull_jobs(
        &self,
        repository_id: &RepositoryId,
    ) -> Result<BTreeMap<PullNumber, Vec<WaitingEntry>>> {
        let (records, id) = (self.records.clone(), repository_id.to_owned());
        let entries = self
            .store
            .read(move |tx| records.queue().waiting_job_entries(tx.state(), &id))
            .await?;
        let mut by_pull = BTreeMap::<_, Vec<_>>::new();
        for entry in entries {
            if let Some(number) = entry.job.run.pull() {
                by_pull.entry(number).or_default().push(entry);
            }
        }
        Ok(by_pull)
    }

    /// Cancel the run of each of the superseded `entries` of
    /// `repository_id` once, and pass each over while it still waits for
    /// admission; one admitted since is left to its claim, which checks it
    /// again. Passing a job over keeps one whose run the forge did not
    /// cancel from joining the queue again.
    async fn pass_over_superseded(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
        forge: &ForgeRepo,
        entries: Vec<WaitingEntry>,
    ) -> Result<()> {
        let mut cancelled = HashSet::new();
        for entry in entries {
            if cancelled.insert(entry.job.run.url.clone()) {
                self.cancel_superseded(daemon, &entry.name, forge, &entry.job.run.url)
                    .await;
            }
            (self.pass_over_job(&entry.id, repository_id, &entry.job)).await?;
        }
        Ok(())
    }

    /// Cancel the superseded `run` of the job of the entry `name` unless it
    /// finished. A cancel that fails tells the user.
    async fn cancel_superseded(
        &self,
        daemon: &dyn Daemon,
        name: &SpaceName,
        forge: &ForgeRepo,
        run: &ItemRef,
    ) {
        let Err(error) = forge
            .cancel_unfinished(&self.forges.user_account(), run)
            .await
        else {
            return;
        };
        let message = format!(
            "CI run {run} is for a PR that moved to a newer head, and cancelling it \
             failed: {error:#}. It may hold the PR's checks; cancel it with \
             shoal ci cancel {run}"
        );
        let (about, kind) = (About::named(Some(name)), AlertKind::RunnerFailed);
        let alert = NewAlert::shoal(kind, about, message);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }
}

/// The jobs of `reported`, which a poll reported to the hub's pool, whose
/// runs are for a PR, by PR, but those `waiting` holds here.
fn pooled_pull_jobs(
    reported: Vec<QueuedJob>,
    waiting: &BTreeMap<PullNumber, Vec<WaitingEntry>>,
) -> BTreeMap<PullNumber, Vec<QueuedJob>> {
    let here: HashSet<&str> = (waiting.values().flatten())
        .map(|entry| entry.job.job.handle.as_str())
        .collect();
    let mut by_pull = BTreeMap::<_, Vec<_>>::new();
    for job in reported {
        if here.contains(job.job.handle.as_str()) {
            continue;
        }
        if let Some(number) = job.run.pull() {
            by_pull.entry(number).or_default().push(job);
        }
    }
    by_pull
}

/// The head of PR `number`, whose jobs wait, or `None`, logged, when it
/// cannot be read.
async fn waiting_pull_head(
    forges: &ForgeAccess,
    forge: &ForgeRepo,
    number: PullNumber,
) -> Option<CommitId> {
    let head = forge
        .numbered_pull_head(&forges.user_account(), number)
        .await;
    head.inspect_err(|error| log!("runner: a PR's jobs stay queued: {error:#}"))
        .ok()
}

#[cfg(test)]
mod tests;
