pub(crate) mod job_log;
pub(crate) mod plain;

use anyhow::{Context, Result, ensure};
use shoal_forge_types::{
    ForgeRepo,
    activity::view::ItemView,
    backends::ForgeKind,
    capability::{Capability, Supports},
    ci::{
        CiAction, JobState,
        checks::{CheckLog, CommitCheck},
        job_failure::{JobEnding, JobFailure, TEST_NAME_BYTES},
    },
    items::{
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
    numbers::{JobId, PullNumber},
};
use shoal_refs::CommitId;

use crate::{
    capability::{self, CapabilityRequests},
    ci::{
        CiCheck, CiSteps, Endpoint, Job, Location, Operation,
        check_names::select_check,
        checks::job_log::{JobLog, MAX_LOG_BYTES},
    },
    items::item::ItemRequests,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Checks: Supports {
    async fn ci_checks(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        head: &str,
    ) -> Result<Vec<CiCheck>>;

    fn locate_job(&self, repo: &ForgeRepo, target: &str) -> Option<Location>;

    /// The link a reader follows to a check's `target`.
    fn check_link(&self, _repo: &ForgeRepo, target: &str) -> String {
        target.into()
    }

    fn short_check_names(&self, _name: &str) -> Vec<String> {
        Vec::new()
    }

    fn ci_operation(
        &self,
        jobs: &[Job],
        selected: &[Job],
        job: &Job,
        action: CiAction,
    ) -> Result<(Operation, Vec<String>)>;

    async fn ci_endpoint(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _head: &str,
        operation: Operation,
    ) -> Result<Endpoint> {
        match operation {
            Operation::Post(endpoint) => Ok(Endpoint::post(endpoint)),
            Operation::ForgejoRun { .. } | Operation::RerunForgejoJob { .. } => {
                anyhow::bail!("not a Forgejo repository")
            }
        }
    }

    async fn failed_check_log(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        pull: &shoal_forge_types::items::reference::ItemRef,
        name: &str,
    ) -> Result<CheckLog> {
        repo.failed_job_log(account, pull, name).await
    }

    async fn failed_commit_log(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        head: &CommitId,
        name: &str,
    ) -> Result<CheckLog> {
        repo.failed_commit_job_log(account, head, name).await
    }

    fn plain_log(&self, log: &str) -> String {
        plain::readable(&plain::without_timestamps(log))
    }

    fn failed_step(&self, _log: &str) -> Option<String> {
        None
    }

    fn job_ending(&self, _log: &str) -> Option<JobEnding> {
        None
    }

    /// The forge's own listing of the failed step, where it has one, names
    /// it better than the log.
    fn job_failure(&self, log: &str, listed_step: Option<String>) -> JobFailure {
        let step = listed_step.or_else(|| self.failed_step(log));
        JobFailure::new(step, self.job_ending(log), log)
    }

    async fn listed_failed_step(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _job: JobId,
    ) -> Option<String> {
        None
    }

    fn job_log_endpoint(&self, _location: Location) -> Result<String> {
        Err(capability::unsupported(self, Capability::ReadJobLogs))
    }
}

#[derive(Debug)]
pub struct NoJobLog {
    pub name: String,
}

impl std::fmt::Display for NoJobLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "check {} is not a CI job in this repository, so Shoal cannot read its log; open its details on the forge",
            self.name
        )
    }
}

impl std::error::Error for NoJobLog {}

const MAX_LOG_ERROR: usize = 512;

const SUMMARY_TESTS: usize = 5;

pub fn failed_log_summary(read: Result<CheckLog>) -> Option<String> {
    Some(match read {
        Ok(log) => (log.failure.clauses(SUMMARY_TESTS, TEST_NAME_BYTES).iter())
            .map(|clause| format!("; {clause}"))
            .collect(),
        Err(error) if error.downcast_ref::<NoJobLog>().is_some() => return None,
        Err(error) => format!(
            "; log unavailable: {}",
            format!("{error:#}")
                .chars()
                .take(MAX_LOG_ERROR)
                .collect::<String>()
        ),
    })
}

pub fn validate_check_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty() && name.len() <= 1024,
        "check name must be nonempty and at most 1024 bytes"
    );
    Ok(())
}

#[shoal_forge_derive::extension(pub CheckRequests, pub(crate) CheckSteps)]
impl ForgeRepo {
    pub async fn failed_check_log(
        &self,
        account: &Account,
        pull: &ItemRef,
        name: &str,
    ) -> Result<CheckLog> {
        self.require(Capability::ReadJobLogs)?;
        pull.belongs_to(self)?;
        self.kind()
            .failed_check_log(self, account, pull, name)
            .await
    }

    /// The log of the failed check `name` on `commit`, such as a merge
    /// queue's candidate, which no PR heads, under its job's link.
    pub async fn failed_commit_check_log(
        &self,
        account: &Account,
        commit: &CommitId,
        name: &str,
    ) -> Result<CheckLog> {
        self.require(Capability::ReadJobLogs)?;
        self.kind()
            .failed_commit_log(self, account, commit, name)
            .await
    }

    pub async fn commit_checks(
        &self,
        account: &Account,
        commit: &CommitId,
    ) -> Result<Vec<CommitCheck>> {
        let checks = self.kind().ci_checks(self, account, commit.as_str()).await;
        let checks = checks.with_context(|| format!("read the checks on {commit}"))?;
        Ok((checks.into_iter())
            .map(|(name, state, target)| CommitCheck {
                name,
                state,
                target: self.kind().check_link(self, &target),
            })
            .collect())
    }

    pub async fn read_failed_logs(&self, account: &Account, views: &mut [ItemView]) {
        if !self.supports(Capability::ReadJobLogs) {
            return;
        }
        for view in views {
            let pull = view.url.clone();
            if pull.kind() != LinkKind::Pr || pull.belongs_to(self).is_err() {
                continue;
            }
            let failed: Vec<String> = view
                .details
                .iter()
                .filter_map(|details| details.pr.as_ref())
                .flat_map(|pr| &pr.checks)
                .filter(|check| check.result.failed())
                .map(|check| check.name.clone())
                .collect();
            for name in failed {
                match self.failed_check_log(account, &pull, &name).await {
                    Ok(log) => view.check_logs.push(log),
                    Err(error) => view
                        .errors
                        .push(format!("{name}: log unavailable: {error:#}")),
                }
            }
        }
    }

    pub(crate) async fn failed_job_log(
        &self,
        account: &Account,
        pull: &ItemRef,
        name: &str,
    ) -> Result<CheckLog> {
        let head = self.pull_head(account, pull).await?;
        let log = self.failed_commit_job_log(account, &head, name).await?;
        Ok(CheckLog {
            url: pull.url().into(),
            ..log
        })
    }

    pub(crate) async fn failed_commit_job_log(
        &self,
        account: &Account,
        head: &CommitId,
        name: &str,
    ) -> Result<CheckLog> {
        let checks = self.kind().ci_checks(self, account, head.as_str()).await?;
        let (name, location, target) = self.failed_job(&checks, name)?;
        let log = self.job_log(account, location).await?;
        let failure = self.kind().job_failure(&log.text, None);
        Ok(CheckLog::from_text(&target, &name, &log.text, failure)
            .lacking_start(log.start_left_out)
            .with_job(target))
    }

    pub async fn pull_head(&self, account: &Account, pull: &ItemRef) -> Result<CommitId> {
        pull.belongs_to(self)?;
        let pull = self.read(account, ItemKind::Pr, pull.pull()?.get()).await?;
        pull.head_sha.context("PR has no head commit")
    }

    pub async fn numbered_pull_head(
        &self,
        account: &Account,
        number: PullNumber,
    ) -> Result<CommitId> {
        let pull = ItemRef::numbered(self, LinkKind::Pr, number.get())?;
        self.pull_head(account, &pull)
            .await
            .with_context(|| format!("read the head of {pull}"))
    }

    pub(crate) async fn job_log(&self, account: &Account, location: Location) -> Result<JobLog> {
        let endpoint = self.repo_endpoint(&self.kind().job_log_endpoint(location)?);
        // GitHub answers with a redirect to where it keeps the log.
        let request = (Request::get(endpoint).tail_limited(MAX_LOG_BYTES)).redirected();
        let served = self
            .read_text(account, &request)
            .await
            .context("fetch job log")?;
        Ok(JobLog::served(&served, |log| self.kind().plain_log(log)))
    }

    fn failed_job(&self, checks: &[CiCheck], name: &str) -> Result<(String, Location, String)> {
        let name = select_check(
            &self.kind(),
            checks.iter().map(|check| check.0.as_str()),
            name,
        )?;
        let (_, _, target) = (checks.iter())
            .find(|check| check.0 == name && check.1 == JobState::Failed)
            .with_context(|| format!("check {name} has not failed"))?;
        let location = self
            .locate(target)
            .ok_or_else(|| NoJobLog { name: name.into() })?;
        Ok((name.into(), location, target.clone()))
    }
}

#[cfg(test)]
mod tests;
