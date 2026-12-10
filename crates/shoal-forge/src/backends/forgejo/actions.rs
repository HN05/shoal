//! Forgejo Actions, which a commit status links by its run's URL.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

use super::Forgejo;
use crate::{
    ci::{
        Job, Location, Operation,
        check_names::select_check,
        checks::{
            Checks, NoJobLog,
            job_log::{JobLog, MAX_LOG_BYTES},
        },
        run_action::Rerun,
    },
    items::item::ItemSteps,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
        response::Text,
    },
};
use shoal_forge_types::{
    ForgeRepo,
    backends::forgejo::runs_path,
    ci::{CiAction, JobState, check_state::CheckState, checks::CheckLog},
    items::link::ItemKind,
    numbers::{JobId, RunId, RunNumber},
};

/// The log of the failed check `name` on the current head of PR `url`.
pub(crate) async fn failed_check_log(
    repo: &ForgeRepo,
    account: &Account,
    pull: &shoal_forge_types::items::reference::ItemRef,
    name: &str,
) -> Result<CheckLog> {
    let url = pull.url();
    let pull = repo
        .read_value(account, ItemKind::Pr, pull.pull()?.get())
        .await?;
    let head = pull["head"]["sha"]
        .as_str()
        .context("PR has no head commit")?;
    let statuses = repo
        .pages(
            account,
            &repo.repo_endpoint(&format!("commits/{head}/statuses")),
        )
        .await?;
    let contexts = statuses
        .iter()
        .filter_map(|status| status["context"].as_str());
    let name = select_check(&Forgejo, contexts, name)?;
    // Forgejo lists newest statuses first, including earlier attempts.
    let status = statuses
        .iter()
        .find(|status| status["context"].as_str() == Some(name))
        .context("check was not found on the PR's current head")?;
    ensure!(
        matches!(status["status"].as_str(), Some("failure" | "error")),
        "check has not failed"
    );
    let no_log = || NoJobLog { name: name.into() };
    let target = status["target_url"].as_str().ok_or_else(no_log)?;
    let (run_number, job_index) = job_location(repo, target).map_err(|_| no_log())?;
    let job_id = failed_job(repo, account, head, run_number, job_index)
        .await?
        .id;
    let endpoint = repo.repo_endpoint(&format!("actions/jobs/{job_id}/logs"));
    let log = job_log(repo, account, &endpoint).await?;
    let step = match listed_failed_step(repo, account, job_id).await {
        None => failed_step(&log.text),
        listed => listed,
    };
    Ok(CheckLog::from_text(url, name, &log.text, step)
        .lacking_start(log.start_left_out)
        .with_job(job_url(repo, target)))
}

/// The names that select the check Forgejo names `<workflow> / <job>
/// (<event>)`: without the event, without the workflow, or without both.
pub(crate) fn short_check_names(name: &str) -> Vec<String> {
    let without_event = (name.strip_suffix(')'))
        .and_then(|rest| rest.rsplit_once(" ("))
        .filter(|(_, event)| is_event(event))
        .map(|(job, _)| job);
    let short = [
        without_event,
        without_event.and_then(without_workflow),
        without_workflow(name),
    ];
    let mut names = Vec::new();
    for short in short
        .into_iter()
        .flatten()
        .filter(|short| !short.is_empty())
    {
        crate::ci::push_new(&mut names, short.to_owned());
    }
    names
}

fn without_workflow(name: &str) -> Option<&str> {
    name.split_once(" / ").map(|(_, job)| job)
}

/// Whether `word` is an event's name, such as `pull_request`.
fn is_event(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// The operation that applies `action` to `job`, and the checks it reaches.
/// One failed job reruns alone, with the jobs that need it; several of one
/// run rerun the run, which Forgejo reruns only once none of its jobs runs.
/// A cancellation cancels the job's run.
pub(crate) fn operation(
    jobs: &[Job],
    selected: &[Job],
    job: &Job,
    action: CiAction,
) -> Result<(Operation, Vec<String>)> {
    let Some(Location::Forgejo {
        run_number,
        job_index,
    }) = job.location
    else {
        bail!("check {} is not a Forgejo Actions job", job.name);
    };
    let in_run = |other: &&Job| run_of(other) == Some(run_number);
    let run = Operation::ForgejoRun { run_number, action };
    match action {
        CiAction::Rerun if selected.iter().filter(in_run).count() > 1 => {
            if let Some(unfinished) = jobs
                .iter()
                .filter(in_run)
                .find(|other| other.state.unfinished())
            {
                bail!(
                    "check {} is still {} in the same workflow run; wait for it or cancel it before rerunning {}",
                    unfinished.name,
                    unfinished.state,
                    job.name
                );
            }
            let names = jobs.iter().filter(in_run).map(|other| other.name.clone());
            Ok((run, names.collect()))
        }
        CiAction::Rerun => Ok((
            Operation::RerunForgejoJob {
                run_number,
                job_index,
            },
            vec![job.name.clone()],
        )),
        CiAction::Cancel => Ok((run, vec![job.name.clone()])),
    }
}

fn run_of(job: &Job) -> Option<RunNumber> {
    match job.location {
        Some(Location::Forgejo { run_number, .. }) => Some(run_number),
        _ => None,
    }
}

/// The failed job at `job_index` in the run numbered `run_number`, which
/// must have run on `head`.
pub(crate) async fn failed_job(
    repo: &ForgeRepo,
    account: &Account,
    head: &str,
    run_number: RunNumber,
    job_index: usize,
) -> Result<Rerun> {
    let run_id = run_id_for(repo, account, run_number, Some(head)).await?;
    let jobs = repo
        .send(
            account,
            &Request::get(repo.repo_endpoint(&format!("actions/runs/{run_id}/jobs"))),
        )
        .await?;
    failed_job_at(&jobs, job_index, run_id)
}

/// The first step the job's step list marks as failing, which Forgejo
/// serves from release 17; older servers do not find the job.
pub(crate) async fn listed_failed_step(
    repo: &ForgeRepo,
    account: &Account,
    job: JobId,
) -> Option<String> {
    let endpoint = repo.repo_endpoint(&format!("actions/jobs/{job}"));
    let job = repo.send(account, &Request::get(endpoint)).await.ok()?;
    failed_listed_step(&job)
}

fn failed_listed_step(job: &Value) -> Option<String> {
    let step = job["steps"]
        .as_array()?
        .iter()
        .find(|step| step["status"] == "failure")?;
    let name = step["name"].as_str()?.trim();
    (!name.is_empty()).then(|| name.chars().take(256).collect())
}

/// The step the runner marks as failing, or the one it started last before
/// the job's failure when that step did not succeed. A job log may mark only
/// its first steps, so a step that succeeded says nothing about which later
/// one failed.
pub(crate) fn failed_step(log: &str) -> Option<String> {
    let mut current = None;
    for line in log.lines() {
        if let Some((_, step)) = line.split_once("⭐ Run ") {
            current = Some(step.trim().chars().take(256).collect());
        }
        if line.contains("✅  Success - ") {
            current = None;
        }
        if let Some((_, step)) = line.split_once("❌  Failure - ") {
            return Some(step.trim().chars().take(256).collect());
        }
        if line.contains("[runner]:") && line.contains("failure") {
            return current;
        }
    }
    None
}

/// Forgejo links a job by its path on the host.
fn job_url(repo: &ForgeRepo, target: &str) -> String {
    if target.starts_with('/') {
        format!("{}://{}{target}", repo.web_scheme(), repo.host)
    } else {
        target.into()
    }
}

/// The API ID of the run numbered `number` in the repository, which must
/// have run on `head` when it names one.
pub(crate) async fn run_id_for(
    repo: &ForgeRepo,
    account: &Account,
    number: RunNumber,
    head: Option<&str>,
) -> Result<RunId> {
    let runs = repo
        .send(
            account,
            &Request::get(repo.repo_endpoint(&format!("actions/runs?run_number={number}"))),
        )
        .await?;
    run_id(&runs, number, head)
}

/// A check's run that ran on an older commit than the PR's head.
#[derive(Debug)]
pub(crate) struct OlderRun {
    number: RunNumber,
}

impl std::fmt::Display for OlderRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the check's run {} ran on an older commit than the PR's head",
            self.number.selector()
        )
    }
}

impl std::error::Error for OlderRun {}

/// Why a check's rerun failed, saying what checks the head instead when
/// its run ran on an older commit.
pub(crate) fn rerun_error(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<OlderRun>() {
        Some(older) => anyhow::anyhow!(
            "{older}, which only a new run on the head checks; push a commit to start one"
        ),
        None => error,
    }
}

/// The state of a run or job from its status.
pub(crate) fn state(status: &Value) -> Result<JobState> {
    Ok(match status.as_str() {
        Some("waiting" | "blocked") => JobState::Waiting,
        Some("running" | "unknown") => JobState::Running,
        Some("failure" | "cancelled") => JobState::Failed,
        Some("success" | "skipped") => JobState::Finished,
        status => anyhow::bail!("unknown Forgejo Actions status {status:?}"),
    })
}

/// The result of a finished run or job from its status.
pub(crate) fn result(status: &Value) -> Option<CheckState> {
    status
        .as_str()
        .and_then(CheckState::parse)
        .and_then(CheckState::result)
}

/// The state of a run's job. A cancelled job was cancelled, while a run's
/// cancelled status can also hide a failed job.
pub(crate) fn job_state(job: &Value) -> Result<JobState> {
    match job["status"].as_str() {
        Some("cancelled") => Ok(JobState::Cancelled),
        _ => state(&job["status"]),
    }
}

/// Whether a pending commit status reports a Forgejo Actions job that no
/// runner has taken, which only its description tells.
pub(crate) fn status_waits(status: &Value) -> bool {
    matches!(
        status["description"].as_str(),
        Some("Waiting to run" | "Blocked by required conditions")
    )
}

/// Whether a failed commit status reports a Forgejo Actions job that was
/// cancelled, which Forgejo reports as failed and only its description
/// tells apart.
pub(crate) fn status_cancelled(status: &Value) -> bool {
    status["description"].as_str() == Some("Has been cancelled")
}

/// The one run a list filtered by `number` holds.
pub(crate) fn numbered_run(runs: &Value, number: RunNumber) -> Result<&Value> {
    let runs = runs["workflow_runs"]
        .as_array()
        .context("Actions runs are not a list")?;
    let [run] = runs.as_slice() else {
        anyhow::bail!("Actions run number did not identify one run")
    };
    ensure!(
        run["index_in_repo"] == number,
        "Actions run does not match its number"
    );
    Ok(run)
}

/// Web URLs use a repository run number and zero-based job index, neither
/// API ID.
pub(crate) fn job_location(repo: &ForgeRepo, target: &str) -> Result<(RunNumber, usize)> {
    let parts =
        runs_path(repo, target).context("check does not link to this repository's Actions job")?;
    let [run, "jobs", job] = parts.as_slice() else {
        anyhow::bail!("invalid Actions job URL")
    };
    let run = run.parse::<u64>().context("invalid Actions run number")?;
    let job = job.parse::<usize>().context("invalid Actions job index")?;
    ensure!(run > 0, "invalid Actions run number");
    Ok((RunNumber::new(run), job))
}

/// The log at `endpoint` as plain text.
pub(crate) async fn job_log(repo: &ForgeRepo, account: &Account, endpoint: &str) -> Result<JobLog> {
    let request = (Request::get(endpoint.to_owned()).text()).tail_limited(MAX_LOG_BYTES);
    let served = served_log(repo, account, &request).await?;
    Ok(JobLog::served(&served, |log| repo.kind().plain_log(log)))
}

/// The whole log at `endpoint` as Forgejo serves it, refused beyond
/// [`MAX_LOG_BYTES`].
pub(crate) async fn whole_job_log(
    repo: &ForgeRepo,
    account: &Account,
    endpoint: &str,
) -> Result<String> {
    let request = (Request::get(endpoint.to_owned()).text()).limited(MAX_LOG_BYTES);
    Ok(served_log(repo, account, &request).await?.body)
}

/// The log `request` asks for, read without following redirects or
/// exposing the login.
async fn served_log(repo: &ForgeRepo, account: &Account, request: &Request) -> Result<Text> {
    let url = format!(
        "{}://{}/api/v1/{}",
        repo.web_scheme(),
        repo.host,
        request.endpoint
    );
    let response =
        (repo.send_signed(account, &url, request).await).context("fetch Forgejo job log")?;
    response.decoded().success_text()
}

fn run_id(runs: &Value, number: RunNumber, head: Option<&str>) -> Result<RunId> {
    let run = numbered_run(runs, number)?;
    if head.is_some_and(|head| super::runs::status_commit(run).as_deref() != Some(head)) {
        return Err(OlderRun { number }.into());
    }
    run["id"]
        .as_u64()
        .filter(|id| *id > 0)
        .map(RunId::new)
        .context("Actions run has no ID")
}

/// The failed job at `index` among the jobs of the run `run`.
fn failed_job_at(jobs: &Value, index: usize, run: RunId) -> Result<Rerun> {
    let job = jobs
        .as_array()
        .and_then(|jobs| jobs.get(index))
        .context("Actions job index was not found")?;
    ensure!(
        job["run_id"] == run,
        "Actions job does not belong to the check's run"
    );
    ensure!(
        matches!(job["status"].as_str(), Some("failure" | "cancelled")),
        "Actions job has not failed"
    );
    let id = (job["id"].as_u64().filter(|id| *id > 0))
        .map(JobId::new)
        .context("Actions job has no ID")?;
    let name = match job["name"].as_str() {
        Some(name) => name.into(),
        None => format!("job {id}"),
    };
    Ok(Rerun {
        id,
        name,
        attempt: job["attempt"].as_u64(),
    })
}

#[cfg(test)]
mod tests;
