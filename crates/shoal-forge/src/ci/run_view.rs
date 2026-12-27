use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use shoal_refs::CommitId;

use crate::{
    capability::CapabilityRequests,
    ci::{checks::Checks, run_action::RunActionSteps, runs::Runs},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    ci::{
        JobState,
        checks::CheckLog,
        job_failure::JobFailure,
        run_action::Run,
        run_view::{JobRef, RunFilter, RunJob, RunView},
    },
};

pub const MAX_RUNS: usize = 100;
const FINISHED_LOOKUP: usize = 20;
pub(crate) const JOBS_PAGE: usize = 100;
const JOB_READS: usize = 8;

pub fn validate_filter(filter: &RunFilter) -> Result<()> {
    ensure!(
        (1..=MAX_RUNS).contains(&filter.limit),
        "limit must be between 1 and {MAX_RUNS}"
    );
    for (field, value) in [
        ("branch", filter.branch.as_deref()),
        ("workflow", filter.workflow.as_deref()),
        ("commit", filter.commit.as_ref().map(CommitId::as_str)),
    ] {
        ensure!(
            value.is_none_or(|value| !value.trim().is_empty()),
            "{field} must be nonempty"
        );
    }
    Ok(())
}

fn find_job<'a>(run: &Run, jobs: &'a [RunJob], job: &JobRef) -> Result<&'a RunJob> {
    let job = &numbered_job(jobs, job);
    let matching = jobs
        .iter()
        .filter(|candidate| match job {
            JobRef::Id(id) => candidate.id == *id,
            JobRef::Name(name) => candidate.name == *name,
        })
        .collect::<Vec<_>>();
    match (job, matching.as_slice()) {
        (_, [found]) => Ok(found),
        (JobRef::Name(name), []) => bail!(
            "run {} has no job {name}; shoal view {} lists its jobs' names and IDs",
            run.url,
            run.url
        ),
        (JobRef::Name(name), _) => bail!(
            "several jobs of {} are named {name}; select one by its ID",
            run.url
        ),
        (JobRef::Id(id), _) => bail!("run {} has no job with ID {id}", run.url),
    }
}

fn numbered_job(jobs: &[RunJob], job: &JobRef) -> JobRef {
    match job {
        JobRef::Name(name) if !jobs.iter().any(|candidate| candidate.name == *name) => {
            name.parse().map_or_else(|_| job.clone(), JobRef::Id)
        }
        _ => job.clone(),
    }
}

#[shoal_forge_derive::extension(pub RunViewRequests, pub(crate) RunViewSteps)]
impl ForgeRepo {
    pub async fn view_run(
        &self,
        account: &Account,
        run: &shoal_forge_types::items::reference::ItemRef,
    ) -> Result<Run> {
        self.require(Capability::ReadRuns)?;
        self.read_run(account, run).await
    }

    pub async fn run_jobs(
        &self,
        account: &Account,
        run: &shoal_forge_types::items::reference::ItemRef,
    ) -> Result<Vec<RunJob>> {
        let run = self.view_run(account, run).await?;
        self.jobs_of(account, &run).await
    }

    pub async fn run_job_log(
        &self,
        account: &Account,
        run: &shoal_forge_types::items::reference::ItemRef,
        job: &JobRef,
    ) -> Result<CheckLog> {
        self.require(Capability::ReadJobLogs)?;
        let run = self.view_run(account, run).await?;
        let jobs = self.jobs_of(account, &run).await?;
        let job = find_job(&run, &jobs, job)?;
        let log = self.kind().run_job_log(self, account, &run, job).await?;
        let listed = self.kind().listed_failed_step(self, account, job.id).await;
        let failure = self.kind().job_failure(&log.text, listed);
        // A running job's log has no end of the job yet.
        let failure = match job.state.unfinished() {
            true => JobFailure {
                ending: None,
                ..failure
            },
            false => failure,
        };
        let log = CheckLog::whole(&run.url, &job.name, log.text, failure)
            .lacking_start(log.start_left_out);
        Ok(match &job.url {
            Some(url) => log.with_job(url.clone()),
            None => log,
        })
    }

    pub(crate) async fn jobs_of(&self, account: &Account, run: &Run) -> Result<Vec<RunJob>> {
        let mut jobs = Vec::new();
        for page in 1.. {
            let Some(path) = self.kind().run_jobs_path(run, page) else {
                break;
            };
            let value = self
                .send(account, &Request::get(self.repo_endpoint(&path)))
                .await?;
            let batch = self.kind().run_jobs(run, jobs.len(), &value)?;
            let full = batch.len() >= JOBS_PAGE;
            jobs.extend(batch);
            if !full {
                break;
            }
        }
        Ok(jobs)
    }

    pub async fn list_runs(&self, account: &Account, filter: &RunFilter) -> Result<Vec<Run>> {
        let runs = self.read_runs(account, filter).await?;
        Ok(futures_util::stream::iter(runs)
            .map(|run| self.settled(account, run))
            .buffered(JOB_READS)
            .collect()
            .await)
    }

    async fn settled(&self, account: &Account, run: Run) -> Run {
        if run.state != JobState::Failed {
            return run;
        }
        match self.jobs_of(account, &run).await {
            Ok(jobs) => RunView::new(run, jobs).run,
            Err(_) => run,
        }
    }

    async fn read_runs(&self, account: &Account, filter: &RunFilter) -> Result<Vec<Run>> {
        self.require(Capability::ReadRuns)?;
        validate_filter(filter)?;
        let read = Request::get(self.repo_endpoint(&self.kind().runs_path(filter)?));
        let value = self.send(account, &read).await?;
        let runs = self
            .kind()
            .listed_runs(&value)
            .context("CI runs are not a list")?;
        runs.iter()
            .take(filter.limit)
            .map(|run| self.kind().run_item(self, run))
            .collect()
    }

    /// The newest runs on `branch`. One the forge lists as cancelled reads as
    /// failed, since only its jobs tell the two apart.
    pub async fn newest_runs(&self, account: &Account, branch: &str) -> Result<Vec<Run>> {
        let filter = RunFilter {
            branch: Some(branch.to_owned()),
            workflow: None,
            commit: None,
            limit: MAX_RUNS,
        };
        self.read_runs(account, &filter).await
    }

    pub async fn newest_finished_run(
        &self,
        account: &Account,
        workflow: Option<&str>,
        branch: &str,
    ) -> Result<Option<Run>> {
        let filter = RunFilter {
            branch: Some(branch.to_owned()),
            workflow: workflow.map(str::to_owned),
            commit: None,
            limit: FINISHED_LOOKUP,
        };
        Ok(newest_finished(self.read_runs(account, &filter).await?))
    }
}

fn newest_finished(runs: Vec<Run>) -> Option<Run> {
    runs.into_iter()
        .find(|run| !run.waiting && !run.state.unfinished())
}

#[cfg(test)]
mod tests;
