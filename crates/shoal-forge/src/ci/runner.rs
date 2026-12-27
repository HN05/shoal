use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    capability::{self, CapabilityRequests},
    ci::{checks::CheckRequests, runs::JobShapes},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::Capability,
    ci::runner::{JobLabels, JobRun, WaitingJob},
    numbers::{JobId, RunId, RunnerId},
    raw::HttpMethod,
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Runners: JobShapes {
    fn runner_program(&self) -> Result<&'static str> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    fn runs_container_jobs(&self) -> bool {
        false
    }

    fn runner_label(&self, label: &str) -> String {
        label.to_owned()
    }

    async fn waiting_jobs(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _labels: &[String],
    ) -> Result<Vec<WaitingJob>> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    fn job_run(&self, _repo: &ForgeRepo, _value: &Value) -> Result<JobRun> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    async fn register_runner(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _name: &str,
    ) -> Result<Option<RegisteredRunner>> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    async fn job_command(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _launch: &JobLaunch<'_>,
    ) -> Result<JobCommand> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    async fn runner_state(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _id: RunnerId,
    ) -> Result<Option<RunnerState>> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    async fn runner_job(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _run: RunId,
        _runner: RunnerId,
    ) -> Result<Option<WaitingJob>> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    async fn job_taker(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _job: &WaitingJob,
    ) -> Result<JobTaker> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    /// A forge whose runner protocol Shoal does not speak cancels none, and
    /// fails the job once its runner reports the stop.
    async fn cancel_runner_job(
        &self,
        _repo: &ForgeRepo,
        _account: &Account,
        _runner: Option<&RegisteredRunner>,
        _job: JobId,
    ) -> Result<bool> {
        Ok(false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredRunner {
    pub id: RunnerId,
    pub uuid: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerState {
    pub busy: bool,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobTaker {
    /// No runner has taken the attempt yet.
    Waiting,
    /// A runner holds the attempt's task, which the forge names no runner of
    /// yet.
    Unnamed,
    Runner(String),
    Nobody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobLaunch<'a> {
    pub runner: Option<&'a RegisteredRunner>,
    pub program: &'a Path,
    pub name: &'a str,
    pub work_dir: &'a Path,
    pub labels: &'a [String],
    pub job: &'a WaitingJob,
    pub backend: JobBackend<'a>,
    /// The machine's cache server, which the job's `actions/cache` steps
    /// reach through its runner; none leaves the job without a cache.
    pub cache: Option<&'a JobCache>,
}

/// The cache server a job's runner forwards the job's cache requests to.
#[derive(Clone, PartialEq, Eq)]
pub struct JobCache {
    pub server: String,
    /// What the runner signs each request with, which the server checks.
    pub secret: String,
}

impl std::fmt::Debug for JobCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("JobCache")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

/// Where a job's steps run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobBackend<'a> {
    /// On the host, in the job's workspace, each step and the workflow's
    /// `env` context with `env`.
    Host { env: &'a [(String, String)] },
    /// In containers, which get their labels and what `mounts` and `env`
    /// give them.
    Container(&'a JobContainers),
}

/// The containers of a job that runs in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobContainers {
    /// The image of a job that names none of its own.
    pub image: String,
    /// The runtime's API, as `DOCKER_HOST` names it, which no container
    /// reaches.
    pub docker_host: String,
    /// The labels every container of the job carries.
    pub labels: Vec<(String, String)>,
    /// The directories of the host every container mounts.
    pub mounts: Vec<JobMount>,
    /// The variables each step and the workflow's `env` context get.
    pub env: Vec<(String, String)>,
}

/// A directory of the host a job's containers mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobMount {
    pub source: PathBuf,
    /// Where the containers see it.
    pub target: PathBuf,
}

impl JobMount {
    /// `path`, which the containers see at its host path.
    pub fn at_host_path(path: PathBuf) -> Self {
        Self {
            target: path.clone(),
            source: path,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JobCommand {
    pub argv: Vec<OsString>,
    /// May be secret.
    pub env: Vec<(String, String)>,
    /// Written readable by the user alone: they hold the runner's configuration
    /// and credentials.
    pub files: Vec<(PathBuf, String)>,
    /// Copied for a runner that writes its credentials and work into its own
    /// directory.
    pub installation: Option<Installation>,
    /// Linked to the job's workspace once the installation is in place.
    pub workspace_links: Vec<PathBuf>,
    pub runner: Option<RunnerId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub entries: Vec<OsString>,
}

#[shoal_forge_derive::extension(pub RunnerRequests)]
impl ForgeRepo {
    pub fn runner_program(&self) -> Result<&'static str> {
        self.kind().runner_program()
    }

    pub fn runs_container_jobs(&self) -> bool {
        self.kind().runs_container_jobs()
    }

    pub async fn require_runner(&self, account: &Account) -> Result<()> {
        self.require_on_server(account, Capability::RunJobs).await
    }

    pub fn runner_label(&self, label: &str) -> String {
        self.kind().runner_label(label)
    }

    /// `labels` as the forge matches them, such as GitHub's whatever their
    /// case.
    pub fn job_labels(&self, labels: &[String]) -> JobLabels {
        (labels.iter())
            .map(|label| self.runner_label(label))
            .collect()
    }

    pub async fn waiting_jobs(
        &self,
        account: &Account,
        labels: &[String],
    ) -> Result<Vec<WaitingJob>> {
        let mut jobs = self.kind().waiting_jobs(self, account, labels).await?;
        for job in &mut jobs {
            job.labels = self.job_labels(&job.labels);
        }
        jobs.sort_by_key(|job| job.id);
        Ok(jobs)
    }

    pub async fn job_run(&self, account: &Account, id: RunId) -> Result<JobRun> {
        let read = Request::get(self.repo_endpoint(&self.kind().job_run_path(id)?));
        let value = self.send(account, &read).await?;
        self.kind().job_run(self, &value)
    }

    pub async fn run_superseded(&self, account: &Account, run: &JobRun) -> Result<bool> {
        let Some(number) = run.pull() else {
            return Ok(false);
        };
        let head = self.numbered_pull_head(account, number).await?;
        Ok(run.superseded_by(&head))
    }

    pub async fn register_runner(
        &self,
        account: &Account,
        name: &str,
    ) -> Result<Option<RegisteredRunner>> {
        self.kind().register_runner(self, account, name).await
    }

    pub async fn delete_runner(&self, account: &Account, id: RunnerId) -> Result<()> {
        let request = self.kind().delete_runner(self, id)?;
        let _gone = self.read_refusable(account, &request, &[404]).await?;
        Ok(())
    }

    pub async fn job_command(
        &self,
        account: &Account,
        launch: &JobLaunch<'_>,
    ) -> Result<JobCommand> {
        self.kind().job_command(self, account, launch).await
    }

    pub async fn runner_state(
        &self,
        account: &Account,
        id: RunnerId,
    ) -> Result<Option<RunnerState>> {
        self.kind().runner_state(self, account, id).await
    }

    pub async fn runner_job(
        &self,
        account: &Account,
        run: RunId,
        runner: RunnerId,
    ) -> Result<Option<WaitingJob>> {
        let job = self.kind().runner_job(self, account, run, runner).await?;
        Ok(job.map(|job| WaitingJob {
            labels: self.job_labels(&job.labels),
            ..job
        }))
    }

    pub async fn job_taker(&self, account: &Account, job: &WaitingJob) -> Result<JobTaker> {
        self.kind().job_taker(self, account, job).await
    }

    /// The forge cancels the job before its runner is stopped, so the runner's
    /// report of the stop does not fail the job.
    pub async fn cancel_runner_job(
        &self,
        account: &Account,
        runner: Option<&RegisteredRunner>,
        job: JobId,
    ) -> Result<bool> {
        self.kind()
            .cancel_runner_job(self, account, runner, job)
            .await
    }
}

/// The runner's hook names here the run of the job it took, as it starts it,
/// since a runner may take another job than the one claimed.
const TOOK_RUN: &str = "took-run";
/// The hook writes this, before it reports the run, when it holds the job
/// back for the daemon.
const AWAITS: &str = "awaits";
/// The daemon writes this once the job's workspace is at the commit of the
/// run the runner took, and `REFUSED` with why it cannot be.
const PREPARED: &str = "prepared";
const REFUSED: &str = "refused";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TookRun {
    pub run: RunId,
    pub awaits: bool,
}

pub fn took_run(work_dir: &Path) -> Result<Option<TookRun>> {
    if [PREPARED, REFUSED]
        .iter()
        .any(|answer| work_dir.join(answer).exists())
    {
        return Ok(None);
    }
    reported_run(work_dir)
}

pub fn reported_run(work_dir: &Path) -> Result<Option<TookRun>> {
    let reported = match std::fs::read_to_string(work_dir.join(TOOK_RUN)) {
        Ok(reported) => reported,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("read the run the runner took"),
    };
    let run = reported
        .trim()
        .parse()
        .with_context(|| format!("the runner took a job of an unknown run: {reported}"))?;
    Ok(Some(TookRun {
        run,
        awaits: work_dir.join(AWAITS).exists(),
    }))
}

pub fn took_job(work_dir: &Path) -> bool {
    work_dir.join(TOOK_RUN).exists()
}

pub fn answer_took_run(work_dir: &Path, answer: Result<(), String>) -> Result<()> {
    let (file, contents) = match answer {
        Ok(()) => (PREPARED, String::new()),
        Err(reason) => (REFUSED, reason),
    };
    let path = work_dir.join(file);
    let partial = work_dir.join(format!("{file}.partial"));
    std::fs::write(&partial, contents).context("answer the runner")?;
    std::fs::rename(&partial, &path).context("answer the runner")
}

/// The hook goes on at once with a job of `run`, whose commit the workspace
/// has; with another run's job it waits for the daemon to move the
/// workspace, failing the job when the daemon refuses or does not answer
/// within ten minutes.
pub(crate) fn took_run_hook(work_dir: &Path, run: RunId, before: &str) -> Result<String> {
    let quoted = |name: &str| shell_quote(&work_dir.join(name));
    let (took, awaits, prepared, refused) = (
        quoted(TOOK_RUN)?,
        quoted(AWAITS)?,
        quoted(PREPARED)?,
        quoted(REFUSED)?,
    );
    Ok(format!(
        "#!/bin/sh\n{before}\
[ \"$GITHUB_RUN_ID\" = {run} ] || : > {awaits} || exit 1\n\
printf '%s\\n' \"$GITHUB_RUN_ID\" > {took}.partial && mv {took}.partial {took} || exit 1\n\
[ \"$GITHUB_RUN_ID\" = {run} ] && exit 0\n\
echo \"Shoal moves this job's workspace to the commit of run $GITHUB_RUN_ID\"\n\
waited=0\n\
while [ \"$waited\" -lt 600 ]; do\n\
[ -e {prepared} ] && exit 0\n\
if [ -e {refused} ]; then cat {refused}; exit 1; fi\n\
sleep 1\n\
waited=$((waited + 1))\n\
done\n\
echo 'Shoal did not move the workspace within ten minutes'\n\
exit 1\n"
    ))
}

fn shell_quote(path: &Path) -> Result<String> {
    let path = path.to_str().context("a path of the job is not UTF-8")?;
    Ok(shlex::try_quote(path)?.into_owned())
}

pub(crate) fn registration(endpoint: String, name: &str) -> Request {
    let body = serde_json::json!({
        "name": name,
        "description": "Shoal runs this repository's CI jobs on this machine",
    });
    Request::new(HttpMethod::Post, endpoint, Some(body))
}

/// `forgejo-runner` reads a token from a `file:` URL.
pub(crate) fn file_url(file: &Path) -> Result<OsString> {
    let path = file
        .to_str()
        .context("the runner's token file is not UTF-8")?;
    Ok(format!("file:{path}").into())
}

#[cfg(test)]
mod tests;
