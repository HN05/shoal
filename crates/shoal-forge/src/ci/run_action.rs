use anyhow::{Context, Result, bail, ensure};
use shoal_refs::CommitId;

use crate::{
    RepoRequests,
    capability::CapabilityRequests,
    ci::{checks::CheckRequests, run_view::RunViewSteps, runs::Runs},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    ci::{
        CiAction,
        run_action::{Run, RunActed},
        run_view::RunJob,
    },
    items::{link::LinkKind, reference::ItemRef},
    numbers::JobId,
    raw::HttpMethod,
};

pub struct PlannedCancels {
    runs: Vec<Run>,
}

impl PlannedCancels {
    pub fn new(runs: Vec<Run>) -> Self {
        Self { runs }
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

pub(crate) enum RunOperation {
    Post(String),
    /// A cancel the forge applies to the run's jobs before it answers.
    CancelAtOnce(String),
    EachFailedJob(fn(JobId) -> String),
}

#[shoal_forge_derive::extension(pub RunActionRequests, pub(crate) RunActionSteps)]
impl ForgeRepo {
    pub async fn find_run(
        &self,
        account: &Account,
        run: &ItemRef,
        action: CiAction,
    ) -> Result<Run> {
        self.require_on_server(account, action.capability()).await?;
        self.read_run(account, run).await
    }

    pub(crate) async fn read_run(&self, account: &Account, run: &ItemRef) -> Result<Run> {
        run.belongs_to(self)?;
        let number = run.run()?;
        let read = Request::get(self.repo_endpoint(&self.kind().run_path(number)));
        let value = self.send(account, &read).await?;
        self.kind().run(self, number, &value)
    }

    /// A forge may name the PR as a PR run's branch, so the PR's head branch is
    /// taken whatever commit of the PR the run ran on.
    pub async fn run_branch(&self, account: &Account, run: &Run) -> Result<Option<String>> {
        let Some(number) = run.pull else {
            return Ok(run.branch.clone());
        };
        let url = ItemRef::numbered(self, LinkKind::Pr, number.get())?;
        let pull = (self.pull_request(account, &url).await)
            .with_context(|| format!("could not read {url}, which {} ran for", run.url))?;
        Ok((!pull.fork).then(|| pull.head.to_string()))
    }

    pub fn cancels_listed_runs(&self) -> bool {
        [Capability::ReadRuns, CiAction::Cancel.capability()]
            .into_iter()
            .all(|capability| self.supports(capability))
    }

    pub async fn cancel_planned(
        &self,
        account: &Account,
        planned: PlannedCancels,
    ) -> Result<Vec<String>> {
        let mut cancelled = Vec::new();
        for run in planned.runs {
            (self
                .act_on_run(account, &run, CiAction::Cancel, false)
                .await)
                .with_context(|| format!("could not cancel {}", run.url))?;
            cancelled.push(run.url);
        }
        Ok(cancelled)
    }

    pub async fn cancel_unfinished(&self, account: &Account, run: &ItemRef) -> Result<()> {
        let run = self.find_run(account, run, CiAction::Cancel).await?;
        if run.state.unfinished() {
            self.act_on_run(account, &run, CiAction::Cancel, false)
                .await?;
        }
        Ok(())
    }

    pub async fn act_on_run(
        &self,
        account: &Account,
        run: &Run,
        action: CiAction,
        failed: bool,
    ) -> Result<RunActed> {
        let jobs = match self.kind().run_operation(run, action, failed)? {
            RunOperation::Post(endpoint) | RunOperation::CancelAtOnce(endpoint) => {
                self.post(account, &endpoint).await?;
                Vec::new()
            }
            RunOperation::EachFailedJob(endpoint) => {
                self.rerun_failed_jobs(account, run, endpoint).await?
            }
        };
        Ok(RunActed {
            url: run.url.clone(),
            action,
            jobs,
        })
    }

    /// Where the forge cancels a run's jobs before it answers, a job still
    /// unfinished after the cancel is one it left to run.
    pub async fn confirm_cancel(&self, account: &Account, run: &Run) -> Result<()> {
        match self.kind().run_operation(run, CiAction::Cancel, false)? {
            RunOperation::CancelAtOnce(_) => self.ensure_cancelled(account, run).await,
            RunOperation::Post(_) | RunOperation::EachFailedJob(_) => Ok(()),
        }
    }

    /// A rerun also restarts the jobs that need the rerun one, so the jobs are
    /// read again after each rerun, and only one still failed is rerun.
    async fn rerun_failed_jobs(
        &self,
        account: &Account,
        run: &Run,
        endpoint: fn(JobId) -> String,
    ) -> Result<Vec<String>> {
        let head = self.pull_head_of(account, run).await?;
        let mut jobs = self.jobs_of(account, run).await?;
        ensure_failed_rerun(run, &jobs, head.as_ref())?;
        let mut rerun = Vec::new();
        while let Some(job) = next_failed_job(&jobs, &rerun) {
            let job = Rerun::of(job);
            self.post(account, &endpoint(job.id))
                .await
                .with_context(|| format!("could not rerun job {}", job.name))?;
            rerun.push(job);
            jobs = self.jobs_of(account, run).await?;
        }
        ensure!(!rerun.is_empty(), "no job of {} has failed", run.url);
        ensure_restarted(&rerun, &jobs)?;
        Ok(rerun.into_iter().map(|job| job.name).collect())
    }

    pub(crate) async fn ensure_cancelled(&self, account: &Account, run: &Run) -> Result<()> {
        let jobs = (self.jobs_of(account, run).await).with_context(|| {
            format!(
                "the forge accepted the cancel of {}, but its jobs could not be read",
                run.url
            )
        })?;
        let unfinished = unfinished(&jobs);
        ensure!(
            unfinished.is_empty(),
            "the forge accepted the cancel of {} but left {} unfinished",
            run.url,
            unfinished.join(", ")
        );
        Ok(())
    }

    async fn pull_head_of(&self, account: &Account, run: &Run) -> Result<Option<CommitId>> {
        match run.pull {
            Some(number) => Ok(Some(self.numbered_pull_head(account, number).await?)),
            None => Ok(None),
        }
    }

    async fn post(&self, account: &Account, endpoint: &str) -> Result<()> {
        let request = Request::new(HttpMethod::Post, self.repo_endpoint(endpoint), None);
        self.send(account, &request).await?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rerun {
    pub(crate) id: JobId,
    pub(crate) name: String,
    pub(crate) attempt: Option<u64>,
}

impl Rerun {
    pub(crate) fn of(job: &RunJob) -> Self {
        Self {
            id: job.id,
            name: job.name.clone(),
            attempt: job.attempt,
        }
    }
}

/// Shoal's runner cancels the jobs of a run its PR's head moved past as
/// superseded.
fn ensure_failed_rerun(run: &Run, jobs: &[RunJob], head: Option<&CommitId>) -> Result<()> {
    let unfinished = unfinished(jobs);
    ensure!(
        unfinished.is_empty(),
        "{} has not finished: {} still running or waiting; wait for it or cancel it before rerunning its failed jobs",
        run.url,
        unfinished.join(", ")
    );
    ensure!(
        !run.state.unfinished(),
        "{} has not finished; wait for it or cancel it before rerunning its failed jobs",
        run.url
    );
    if let (Some(head), Some(checked), Some(pull)) = (head, &run.pull_head, run.pull)
        && checked != head
    {
        bail!(
            "{} checked {}, an older head of {} than {}; only a new run on the head checks the head",
            run.url,
            pull.selector(),
            checked.short(),
            head.short()
        );
    }
    Ok(())
}

fn unfinished(jobs: &[RunJob]) -> Vec<&str> {
    (jobs.iter())
        .filter(|job| job.state.unfinished())
        .map(|job| job.name.as_str())
        .collect()
}

fn next_failed_job<'a>(jobs: &'a [RunJob], rerun: &[Rerun]) -> Option<&'a RunJob> {
    (jobs.iter()).find(|job| job.state.rerunnable() && !rerun.iter().any(|done| done.id == job.id))
}

/// A forge may accept a rerun but leave the job stopped at its attempt. A
/// job at a later attempt, or under another ID, restarted.
pub(crate) fn ensure_restarted(rerun: &[Rerun], jobs: &[RunJob]) -> Result<()> {
    let unrestarted: Vec<&str> = (rerun.iter())
        .filter(|done| {
            jobs.iter().any(|job| {
                job.id == done.id && job.state.rerunnable() && job.attempt == done.attempt
            })
        })
        .map(|done| done.name.as_str())
        .collect();
    ensure!(
        unrestarted.is_empty(),
        "the forge accepted the rerun of {} but did not restart it",
        unrestarted.join(", ")
    );
    Ok(())
}

#[cfg(test)]
mod tests;
