use anyhow::{Context, Result};
use serde_json::{Value, json};
use shoal_refs::CommitId;

use super::{GitHub, actions};
use crate::{
    ci::checks::job_log::JobLog,
    ci::{
        Location,
        approval::RUNS_PAGE,
        checks::CheckSteps,
        run::{NewRun, workflow_segment},
        run_action::RunOperation,
        run_view::JOBS_PAGE,
        runs::Runs,
    },
    items::item::text,
    transport::{
        account::Account,
        api::{Request, TransportRequests, encode},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    ci::{
        CiAction,
        run_action::Run,
        run_view::{RunFilter, RunJob},
    },
    numbers::{JobId, PullNumber, RunId, RunNumber},
    raw::HttpMethod,
};

impl Runs for GitHub {
    /// GitHub accepts the dispatch without reporting the run it starts.
    fn start_run(&self, repo: &ForgeRepo, run: &NewRun) -> Result<Request> {
        let workflow = run.workflow_file(self)?;
        Ok(Request::new(
            HttpMethod::Post,
            repo.repo_endpoint(&format!("actions/workflows/{workflow}/dispatches")),
            Some(json!({"ref": run.branch, "inputs": run.inputs})),
        ))
    }

    fn run_path(&self, number: RunNumber) -> String {
        format!("actions/runs/{number}")
    }

    fn run_item(&self, repo: &ForgeRepo, value: &Value) -> Result<Run> {
        let path = text(&value["path"]);
        Ok(Run {
            id: RunId::new(value["id"].as_u64().context("Actions run has no ID")?),
            url: text(&value["html_url"]).context("Actions run has no URL")?,
            branch: text(&value["head_branch"]),
            workflow: path.map(|path| path.rsplit('/').next().unwrap_or_default().into()),
            commit: text(&value["head_sha"]).map(CommitId::from),
            pull: pull_of(repo, value),
            state: actions::state(value)?,
            result: actions::result(value),
            waiting: value["conclusion"] == "action_required",
            pull_head: None,
            finish: value["run_attempt"]
                .as_u64()
                .map(|attempt| attempt.to_string()),
            fork: on_fork(repo, value),
        })
    }

    fn runs_path(&self, filter: &RunFilter) -> Result<String> {
        let mut path = match &filter.workflow {
            Some(workflow) => format!("actions/workflows/{}/runs", workflow_segment(workflow)?),
            None => "actions/runs".into(),
        };
        path.push_str(&format!("?per_page={}", filter.limit));
        if let Some(branch) = &filter.branch {
            path.push_str(&format!("&branch={}", encode(branch, false)));
        }
        if let Some(commit) = &filter.commit {
            path.push_str(&format!("&head_sha={}", encode(commit.as_str(), false)));
        }
        Ok(path)
    }

    fn waiting_runs_path(&self, head: &str, page: u32) -> Option<String> {
        Some(format!(
            "actions/runs?head_sha={}&status=action_required&per_page={RUNS_PAGE}&page={page}",
            encode(head, false)
        ))
    }

    fn run_jobs_path(&self, run: &Run, page: u32) -> Option<String> {
        Some(format!(
            "actions/runs/{}/jobs?per_page={JOBS_PAGE}&page={page}",
            run.id
        ))
    }

    fn run_jobs(&self, _run: &Run, _offset: usize, value: &Value) -> Result<Vec<RunJob>> {
        let jobs = value["jobs"]
            .as_array()
            .context("Actions jobs are not a list")?;
        jobs.iter()
            .map(|job| {
                Ok(RunJob {
                    id: JobId::new(job["id"].as_u64().context("Actions job has no ID")?),
                    name: text(&job["name"]).context("Actions job has no name")?,
                    state: actions::job_state(job)?,
                    result: actions::result(job),
                    url: text(&job["html_url"]),
                    handle: None,
                    attempt: None,
                    started_at: text(&job["started_at"]),
                    finished_at: text(&job["completed_at"]),
                })
            })
            .collect()
    }

    async fn run_job_log(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        run: &Run,
        job: &RunJob,
    ) -> Result<JobLog> {
        let location = Location::GitHub {
            run: run.id,
            job: job.id,
        };
        repo.job_log(account, location).await
    }

    fn run_operation(&self, run: &Run, action: CiAction, failed: bool) -> Result<RunOperation> {
        let id = run.id;
        Ok(RunOperation::Post(match (action, failed) {
            (CiAction::Rerun, false) => format!("actions/runs/{id}/rerun"),
            (CiAction::Rerun, true) => format!("actions/runs/{id}/rerun-failed-jobs"),
            (CiAction::Cancel, _) => format!("actions/runs/{id}/cancel"),
        }))
    }

    fn approve_endpoint(&self, run: &Run) -> Result<String> {
        Ok(format!("actions/runs/{}/approve", run.id))
    }
}

/// Whether `run` ran on a branch of another repository than `repo`, as a
/// fork's PR does.
pub(super) fn on_fork(repo: &ForgeRepo, run: &Value) -> bool {
    let head = text(&run["head_repository"]["full_name"]);
    head.is_some_and(|head| !head.eq_ignore_ascii_case(&repo.path))
}

/// GitHub lists the PRs whose head commit or branch is the run's, which may
/// belong to another repository, also for a push's run, which ran for its
/// branch instead.
fn pull_of(repo: &ForgeRepo, run: &Value) -> Option<PullNumber> {
    if !run["event"].as_str()?.starts_with("pull_request") {
        return None;
    }
    let prefix = format!("/repos/{}/pulls/", repo.path).to_ascii_lowercase();
    run["pull_requests"]
        .as_array()?
        .iter()
        .filter(|pull| {
            (pull["url"].as_str()).is_some_and(|url| url.to_ascii_lowercase().contains(&prefix))
        })
        .find_map(|pull| pull["number"].as_u64())
        .map(PullNumber::new)
}
