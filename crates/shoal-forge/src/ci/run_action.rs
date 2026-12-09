//! Rerunning and cancelling one CI workflow run. A PR's checks are acted on
//! through [`shoal_forge_types::ci::CiAction`] on its head instead.
use anyhow::{Context, Result, bail, ensure};
use shoal_refs::CommitId;

use crate::{
    RepoRequests,
    capability::CapabilityRequests,
    ci::{
        checks::CheckRequests,
        run_view::RunViewSteps,
        runs::{JobShapes, Runs},
    },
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

/// What became of a job [`RunActionRequests::rerun_job`] was to rerun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobRerun {
    /// The forge reruns it.
    Rerun,
    /// Its run has yet to finish, so it cannot be rerun yet.
    Unfinished,
    /// It passed, or its run no longer has it, so it needs no rerun.
    Settled,
}

/// The runs a check without side effects chose to cancel, which only
/// [`RunActionRequests::cancel_planned`] acts on.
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

/// The requests that apply an action to a run.
pub(crate) enum RunOperation {
    /// POST to this endpoint under the repository's.
    Post(String),
    /// POST to the endpoint under the repository's that each failed job's ID
    /// gives, one job at a time.
    EachFailedJob(fn(JobId) -> String),
}

/// Finding runs and acting on them.
#[shoal_forge_derive::extension(pub RunActionRequests, pub(crate) RunActionSteps)]
impl ForgeRepo {
    /// The run `run`, once the forge is known to apply `action` to runs.
    pub async fn find_run(
        &self,
        account: &Account,
        run: &ItemRef,
        action: CiAction,
    ) -> Result<Run> {
        self.require_on_server(account, action.capability()).await?;
        self.read_run(account, run).await
    }

    /// The run `run`.
    pub(crate) async fn read_run(&self, account: &Account, run: &ItemRef) -> Result<Run> {
        run.belongs_to(self)?;
        let number = run.run()?;
        let read = Request::get(self.repo_endpoint(&self.kind().run_path(number)));
        let value = self.send(account, &read).await?;
        self.kind().run(self, number, &value)
    }

    /// The branch of this repository `run` is of: the head branch of the PR
    /// it ran for, whatever commit of the PR it ran on, since a forge may
    /// name the PR as its branch, otherwise the branch it ran on. A fork's
    /// PR has none here.
    pub async fn run_branch(&self, account: &Account, run: &Run) -> Result<Option<String>> {
        let Some(number) = run.pull else {
            return Ok(run.branch.clone());
        };
        let url = ItemRef::numbered(self, LinkKind::Pr, number.get())?;
        let pull = (self.pull_request(account, &url).await)
            .with_context(|| format!("could not read {url}, which {} ran for", run.url))?;
        Ok((!pull.fork).then(|| pull.head.to_string()))
    }

    /// Whether the forge lists runs and cancels them, as cancelling the runs
    /// a listing finds takes.
    pub fn cancels_listed_runs(&self) -> bool {
        [Capability::ReadRuns, CiAction::Cancel.capability()]
            .into_iter()
            .all(|capability| self.supports(capability))
    }

    /// Cancel the runs `planned` holds, returning their web URLs. A failed
    /// cancel stops the rest.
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

    /// Cancel `run` unless it has finished.
    pub async fn cancel_unfinished(&self, account: &Account, run: &ItemRef) -> Result<()> {
        let run = self.find_run(account, run, CiAction::Cancel).await?;
        if run.state.unfinished() {
            self.act_on_run(account, &run, CiAction::Cancel, false)
                .await?;
        }
        Ok(())
    }

    /// Apply `action` to `run`; `failed` reruns only its failed jobs.
    pub async fn act_on_run(
        &self,
        account: &Account,
        run: &Run,
        action: CiAction,
        failed: bool,
    ) -> Result<RunActed> {
        let jobs = match self.kind().run_operation(run, action, failed)? {
            RunOperation::Post(endpoint) => {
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

    /// Rerun the job `id` of the run `url` once the run has finished with
    /// it failed or cancelled. A later attempt of the job has an ID of its
    /// own, so a run without `id` needs no rerun of it.
    pub async fn rerun_job(&self, account: &Account, url: &ItemRef, id: JobId) -> Result<JobRerun> {
        let run = self.find_run(account, url, CiAction::Rerun).await?;
        if run.state.unfinished() {
            return Ok(JobRerun::Unfinished);
        }
        let jobs = self.jobs_of(account, &run).await?;
        let Some(job) = jobs.iter().find(|job| job.id == id) else {
            return Ok(JobRerun::Settled);
        };
        if !job.state.rerunnable() {
            return Ok(JobRerun::Settled);
        }
        let endpoint = self.kind().rerun_job_endpoint(job.id)?;
        (self.post(account, &endpoint).await)
            .with_context(|| format!("could not rerun job {}", job.name))?;
        Ok(JobRerun::Rerun)
    }

    /// Rerun each failed job of `run` at the endpoint its ID gives, once
    /// the run has finished on its PR's head, and return their names. A
    /// rerun also restarts the jobs that need the rerun one, so the jobs are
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

    /// The head of the PR of this repository `run` ran for, if any.
    async fn pull_head_of(&self, account: &Account, run: &Run) -> Result<Option<CommitId>> {
        match run.pull {
            Some(number) => Ok(Some(self.numbered_pull_head(account, number).await?)),
            None => Ok(None),
        }
    }

    /// POST to `endpoint` under the repository's.
    async fn post(&self, account: &Account, endpoint: &str) -> Result<()> {
        let request = Request::new(HttpMethod::Post, self.repo_endpoint(endpoint), None);
        self.send(account, &request).await?;
        Ok(())
    }
}

/// A job a rerun reached, as it stood before the rerun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rerun {
    pub(crate) id: JobId,
    pub(crate) name: String,
    pub(crate) attempt: Option<u64>,
}

impl Rerun {
    fn of(job: &RunJob) -> Self {
        Self {
            id: job.id,
            name: job.name.clone(),
            attempt: job.attempt,
        }
    }
}

/// Refuse to rerun the failed `jobs` of `run` while it has yet to finish,
/// or once `head`, the head of the PR it ran for, moved past the head it
/// checked: Shoal's runner cancels the jobs of such a run as superseded.
fn ensure_failed_rerun(run: &Run, jobs: &[RunJob], head: Option<&CommitId>) -> Result<()> {
    let unfinished: Vec<&str> = (jobs.iter())
        .filter(|job| job.state.unfinished())
        .map(|job| job.name.as_str())
        .collect();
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

/// The first failed job among `jobs` that is not among the jobs `rerun`.
fn next_failed_job<'a>(jobs: &'a [RunJob], rerun: &[Rerun]) -> Option<&'a RunJob> {
    (jobs.iter()).find(|job| job.state.rerunnable() && !rerun.iter().any(|done| done.id == job.id))
}

/// Refuse when `jobs`, read after the reruns of `rerun`, show any of those
/// still stopped at the attempt it stopped at: the forge accepted its rerun
/// but did not restart it. A job at a later attempt, or under another ID,
/// restarted.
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
