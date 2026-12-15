use std::sync::Mutex;

use serde_json::json;
use shoal_forge_types::{backends::ForgeKind, ci::JobState, items::link::LinkKind};

use super::*;
use crate::test_support::{Server, agent_on, repo_on};

fn job(state: JobState, handle: &str, attempt: u64) -> RunJob {
    RunJob {
        id: JobId::new(2),
        name: "rust".into(),
        state,
        handle: Some(handle.into()),
        attempt: Some(attempt),
        result: None,
        url: None,
        started_at: None,
        finished_at: None,
    }
}

#[test]
fn a_stop_waits_for_its_own_attempt_and_never_retries_a_replacement() -> Result<()> {
    for (state, expected) in [
        (JobState::Running, Decision::Wait),
        (JobState::Waiting, Decision::Wait),
        (JobState::Cancelled, Decision::Retry),
        (JobState::Failed, Decision::Retry),
        (JobState::Finished, Decision::Settle),
    ] {
        let current = job(state, "second", 2);
        let decide = |handle| RetryPolicy::ByHandle.decide(&current, handle);
        assert_eq!(decide(Some("second"))?, expected, "{state:?}");
        assert_eq!(decide(Some("first"))?, Decision::Settle, "{state:?}");
        assert_eq!(decide(None)?, Decision::Settle, "{state:?}");
    }
    Ok(())
}

#[test]
fn a_migrated_stop_can_retry_the_first_attempt() -> Result<()> {
    let mut first = job(JobState::Cancelled, "first", 1);
    assert_eq!(RetryPolicy::ByHandle.decide(&first, None)?, Decision::Retry);
    first.handle = None;
    assert!(RetryPolicy::ByHandle.decide(&first, Some("first")).is_err());
    Ok(())
}

async fn retry(server: &Server, kind: ForgeKind, id: u64) -> Result<JobRerun> {
    let repo = repo_on(server, kind, "team/repo");
    let url = ItemRef::numbered(&repo, LinkKind::Ci, 12)?;
    repo.rerun_job(
        &agent_on(server, "agent"),
        &url,
        JobId::new(id),
        Some("first"),
    )
    .await
}

#[tokio::test]
async fn a_refused_or_ignored_retry_stays_pending_until_the_job_restarts() -> Result<()> {
    let requests = Mutex::new(0);
    let server = Server::start(move |request| {
        let mut posts = requests.lock().unwrap();
        let body = match request.line.as_str() {
            "GET /api/v1/version" => json!({"version": "17.0.1+gitea-1.22.0"}),
            "GET /api/v1/repos/team/repo/actions/runs?run_number=12" => {
                json!({"workflow_runs": [{"id": 9, "index_in_repo": 12, "status": "running"}]})
            }
            "GET /api/v1/repos/team/repo/actions/runs/9/jobs" => {
                let (handle, attempt) = if *posts < 3 {
                    ("first", 1)
                } else {
                    ("second", 2)
                };
                json!([
                    {"id": 1, "name": "crates", "status": "running"},
                    {"id": 2, "name": "rust", "status": "cancelled", "attempt": attempt, "handle": handle},
                    {"id": 3, "name": "lint", "status": "failure"}
                ])
            }
            "POST /api/v1/repos/team/repo/actions/jobs/2/rerun" => {
                *posts += 1;
                let status = if *posts == 1 { 409 } else { 204 };
                return (status, Vec::new(), Vec::new());
            }
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    let rerun = |id| retry(&server, ForgeKind::Forgejo, id);
    assert!(rerun(2).await.is_err());
    let error = rerun(2).await.unwrap_err().to_string();
    assert!(error.contains("did not restart"), "{error}");
    assert_eq!(rerun(2).await?, JobRerun::Rerun);
    assert_eq!(rerun(2).await?, JobRerun::Settled);
    assert_eq!(rerun(7).await?, JobRerun::Settled);
    let posts: Vec<_> = server
        .received()
        .into_iter()
        .map(|request| request.line)
        .filter(|line| line.starts_with("POST"))
        .collect();
    assert_eq!(
        posts,
        ["POST /api/v1/repos/team/repo/actions/jobs/2/rerun"; 3]
    );
    Ok(())
}

#[tokio::test]
async fn github_and_gitlab_wait_for_the_run_before_reading_jobs() -> Result<()> {
    for (kind, run) in [
        (
            ForgeKind::GitHub,
            json!({"id":12, "html_url":"https://github.com/team/repo/actions/runs/12", "status":"in_progress"}),
        ),
        (
            ForgeKind::GitLab,
            json!({"id":12, "web_url":"https://gitlab.com/team/repo/-/pipelines/12", "status":"running"}),
        ),
    ] {
        let server = Server::start(move |_| (200, Vec::new(), run.to_string().into()));
        assert_eq!(retry(&server, kind, 2).await?, JobRerun::Unfinished);
        assert_eq!(server.received().len(), 1);
    }
    Ok(())
}
