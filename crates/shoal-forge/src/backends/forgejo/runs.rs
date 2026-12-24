use anyhow::{Context, Result};
use serde_json::{Value, json};
use shoal_refs::CommitId;

use super::{Forgejo, actions};
use crate::{
    ci::checks::job_log::JobLog,
    ci::{
        approval::RUNS_PAGE, run::NewRun, run_action::RunOperation, runs::Runs,
        stopped::RetryPolicy,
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

impl Runs for Forgejo {
    fn stopped_job_retry(&self) -> RetryPolicy {
        RetryPolicy::ByHandle
    }

    /// Forgejo reports the run it starts when asked to; Gitea ignores the
    /// request and reports none.
    fn start_run(&self, repo: &ForgeRepo, run: &NewRun) -> Result<Request> {
        let workflow = run.workflow_file(self)?;
        Ok(Request::new(
            HttpMethod::Post,
            repo.repo_endpoint(&format!("actions/workflows/{workflow}/dispatches")),
            Some(json!({"ref": run.branch, "inputs": run.inputs, "return_run_info": true})),
        ))
    }

    fn started_run_url(&self, repo: &ForgeRepo, response: &Value) -> Option<String> {
        let number = response["run_number"].as_u64()?;
        Some(format!("{}/actions/runs/{number}", repo.repository_url()))
    }

    /// Forgejo links a run by its number in the repository, not its API ID.
    fn run_path(&self, number: RunNumber) -> String {
        format!("actions/runs?run_number={number}")
    }

    fn run(&self, repo: &ForgeRepo, number: RunNumber, value: &Value) -> Result<Run> {
        self.run_item(repo, actions::numbered_run(value, number)?)
    }

    fn run_item(&self, repo: &ForgeRepo, value: &Value) -> Result<Run> {
        let number = value["index_in_repo"]
            .as_u64()
            .context("Actions run has no number")?;
        Ok(Run {
            id: RunId::new(value["id"].as_u64().context("Actions run has no ID")?),
            url: format!("{}/actions/runs/{number}", repo.repository_url()),
            branch: text(&value["prettyref"]),
            workflow: text(&value["workflow_id"]),
            commit: commit_of(value).map(CommitId::from),
            pull: pull_of(value),
            state: actions::state(&value["status"])?,
            result: actions::result(&value["status"]),
            waiting: value["need_approval"] == true,
            pull_head: pull_of(value).and(status_commit(value)).map(CommitId::from),
            // A rerun starts the run's times over.
            finish: text(&value["stopped"]),
            fork: on_fork(value),
        })
    }

    /// The list reads a page only when it names one.
    fn runs_path(&self, filter: &RunFilter) -> Result<String> {
        let mut path = format!("actions/runs?limit={}&page=1", filter.limit);
        if let Some(branch) = &filter.branch {
            let reference = format!("refs/heads/{branch}");
            path.push_str(&format!("&ref={}", encode(&reference, false)));
        }
        if let Some(workflow) = &filter.workflow {
            path.push_str(&format!("&workflow_id={}", encode(workflow, false)));
        }
        if let Some(commit) = &filter.commit {
            path.push_str(&format!("&head_sha={}", encode(commit.as_str(), false)));
        }
        Ok(path)
    }

    /// Forgejo marks the runs that wait for approval among the commit's.
    fn waiting_runs_path(&self, head: &str, page: u32) -> Option<String> {
        Some(format!(
            "actions/runs?limit={RUNS_PAGE}&page={page}&head_sha={}",
            encode(head, false)
        ))
    }

    /// Forgejo lists every job of a run at once.
    fn run_jobs_path(&self, run: &Run, page: u32) -> Option<String> {
        (page == 1).then(|| format!("actions/runs/{}/jobs", run.id))
    }

    /// The web UI links a job by its index in the run.
    fn run_jobs(&self, run: &Run, offset: usize, value: &Value) -> Result<Vec<RunJob>> {
        let jobs = value.as_array().context("Actions jobs are not a list")?;
        jobs.iter()
            .enumerate()
            .map(|(index, job)| {
                let index = offset + index;
                Ok(RunJob {
                    id: JobId::new(job["id"].as_u64().context("Actions job has no ID")?),
                    name: text(&job["name"]).context("Actions job has no name")?,
                    state: actions::job_state(job)?,
                    result: actions::result(&job["status"]),
                    url: Some(format!("{}/jobs/{index}", run.url)),
                    handle: text(&job["handle"]),
                    attempt: job["attempt"].as_u64(),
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
        _run: &Run,
        job: &RunJob,
    ) -> Result<JobLog> {
        let endpoint = repo.repo_endpoint(&format!("actions/jobs/{}/logs", job.id));
        actions::job_log(repo, account, &endpoint).await
    }

    /// Forgejo reruns failed jobs one by one; one run accepts several job reruns
    /// in a row, also while it runs again. It cancels a run's jobs in the
    /// request.
    fn run_operation(&self, run: &Run, action: CiAction, failed: bool) -> Result<RunOperation> {
        let id = run.id;
        Ok(match (action, failed) {
            (CiAction::Rerun, false) => RunOperation::Post(format!("actions/runs/{id}/rerun")),
            (CiAction::Rerun, true) => {
                RunOperation::EachFailedJob(|job| format!("actions/jobs/{job}/rerun"))
            }
            (CiAction::Cancel, _) => {
                RunOperation::CancelAtOnce(format!("actions/runs/{id}/cancel"))
            }
        })
    }
}

/// Whether a PR event's run ran on a fork's branch: its PR's head is in
/// another repository than its base.
pub(super) fn on_fork(run: &Value) -> bool {
    let Some(payload) = pull_payload(run) else {
        return false;
    };
    let pull = &payload["pull_request"];
    let (head, base) = (
        text(&pull["head"]["repo"]["full_name"]),
        text(&pull["base"]["repo"]["full_name"]),
    );
    matches!((head, base), (Some(head), Some(base)) if !head.eq_ignore_ascii_case(&base))
}

/// Only a PR event's payload names the PR a run ran for.
pub(super) fn pull_of(run: &Value) -> Option<PullNumber> {
    let payload = pull_payload(run)?;
    payload["pull_request"]["number"]
        .as_u64()
        .or_else(|| payload["number"].as_u64())
        .map(PullNumber::new)
}

/// A run of a PR's head ran on the head its payload names, where Forgejo
/// posts its statuses: its `commit_sha` can name an earlier head when the
/// PR's branch is force-pushed.
pub(super) fn commit_of(run: &Value) -> Option<String> {
    if on_pull_head(run) {
        status_commit(run)
    } else {
        text(&run["commit_sha"])
    }
}

/// A PR event's run posts its statuses on the PR's head its payload names,
/// whatever commit it ran on.
pub(super) fn status_commit(run: &Value) -> Option<String> {
    let head = pull_payload(run).and_then(|payload| text(&payload["pull_request"]["head"]["sha"]));
    head.or_else(|| text(&run["commit_sha"]))
}

/// Other runs a PR event starts, such as `pull_request_target`'s and a
/// comment's, run on the base branch's commit, which Forgejo records only in
/// the workflow's trigger, or in the event where it names no trigger.
pub(super) fn on_pull_head(run: &Value) -> bool {
    let trigger = match &run["trigger_event"] {
        Value::Null => &run["event"],
        trigger => trigger,
    };
    trigger == "pull_request"
}

fn pull_payload(run: &Value) -> Option<Value> {
    if !run["event"].as_str()?.starts_with("pull_request") {
        return None;
    }
    serde_json::from_str(run["event_payload"].as_str()?).ok()
}
