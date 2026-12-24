use serde_json::{Value, json};

use super::*;
use crate::{
    CommitId,
    ci::runs::{JobShapes, Runs},
};
use shoal_forge_types::{
    ci::{JobState, check_state::CheckState, run_view::RunJob},
    numbers::{PullNumber, RunId, RunNumber},
};

fn run(id: u64) -> Run {
    Run {
        id: RunId::new(id),
        url: String::new(),
        branch: None,
        workflow: None,
        commit: None,
        pull: None,
        state: JobState::Finished,
        result: Some(CheckState::Success),
        waiting: false,
        pull_head: None,
        finish: None,
        fork: false,
    }
}

#[test]
fn each_forge_acts_on_a_run_its_own_way() -> Result<()> {
    let endpoint = |remote: &str, action, failed| -> Result<String> {
        let operation = ForgeRepo::parse(remote)?
            .kind()
            .run_operation(&run(9), action, failed)?;
        Ok(match operation {
            RunOperation::Post(endpoint) => endpoint,
            RunOperation::CancelAtOnce(endpoint) => format!("at once {endpoint}"),
            RunOperation::EachFailedJob(endpoint) => format!("each of {}", endpoint(JobId::new(7))),
        })
    };
    let github = "https://github.com/team/repo";
    assert_eq!(
        endpoint(github, CiAction::Rerun, false)?,
        "actions/runs/9/rerun"
    );
    assert_eq!(
        endpoint(github, CiAction::Rerun, true)?,
        "actions/runs/9/rerun-failed-jobs"
    );
    assert_eq!(
        endpoint(github, CiAction::Cancel, false)?,
        "actions/runs/9/cancel"
    );
    // GitLab retries a pipeline's failed jobs either way.
    let gitlab = "https://gitlab.com/team/repo";
    assert_eq!(
        endpoint(gitlab, CiAction::Rerun, false)?,
        "pipelines/9/retry"
    );
    assert_eq!(
        endpoint(gitlab, CiAction::Cancel, false)?,
        "pipelines/9/cancel"
    );
    // Forgejo reruns failed jobs one by one.
    let forgejo = "https://codeberg.org/team/repo";
    assert_eq!(
        endpoint(forgejo, CiAction::Rerun, false)?,
        "actions/runs/9/rerun"
    );
    assert_eq!(
        endpoint(forgejo, CiAction::Rerun, true)?,
        "each of actions/jobs/7/rerun"
    );
    assert_eq!(
        endpoint(forgejo, CiAction::Cancel, false)?,
        "at once actions/runs/9/cancel"
    );
    let job = |remote: &str| -> Result<String> {
        ForgeRepo::parse(remote)?
            .kind()
            .rerun_job_endpoint(JobId::new(7))
    };
    assert_eq!(job(github)?, "actions/jobs/7/rerun");
    assert_eq!(job("https://gitlab.com/team/repo")?, "jobs/7/retry");
    assert_eq!(job(forgejo)?, "actions/jobs/7/rerun");
    Ok(())
}

#[test]
fn runs_read_their_branch_workflow_commit_and_state_from_the_forge() -> Result<()> {
    let read = |remote: &str, value| -> Result<Run> {
        let repo = ForgeRepo::parse(remote)?;
        repo.kind().run(&repo, RunNumber::new(12), &value)
    };
    assert_eq!(
        read(
            "https://github.com/team/repo",
            json!({"id": 12, "html_url": "https://github.com/team/repo/actions/runs/12",
                    "head_branch": "topic", "path": ".github/workflows/ci.yml",
                    "head_sha": "abc", "status": "completed", "conclusion": "failure"})
        )?,
        Run {
            id: RunId::new(12),
            url: "https://github.com/team/repo/actions/runs/12".into(),
            branch: Some("topic".into()),
            workflow: Some("ci.yml".into()),
            commit: Some("abc".into()),
            pull: None,
            state: JobState::Failed,
            result: Some(CheckState::Failure),
            waiting: false,
            pull_head: None,
            finish: None,
            fork: false,
        }
    );
    let tag = read(
        "https://gitlab.com/team/repo",
        json!({"id": 12, "web_url": "https://gitlab.com/team/repo/-/pipelines/12",
                "ref": "v1", "tag": true, "sha": "def", "status": "running"}),
    )?;
    assert_eq!(
        (
            tag.branch,
            tag.commit.as_ref().map(CommitId::as_str),
            tag.state
        ),
        (None, Some("def"), JobState::Running)
    );
    let forgejo = read(
        "https://codeberg.org/team/repo",
        json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12, "prettyref": "topic",
                "workflow_id": "deps.yml", "commit_sha": "123", "status": "success"}]}),
    )?;
    assert_eq!(
        forgejo,
        Run {
            id: RunId::new(9331),
            url: "https://codeberg.org/team/repo/actions/runs/12".into(),
            branch: Some("topic".into()),
            workflow: Some("deps.yml".into()),
            commit: Some("123".into()),
            pull: None,
            state: JobState::Finished,
            result: Some(CheckState::Success),
            waiting: false,
            pull_head: None,
            finish: None,
            fork: false,
        }
    );
    assert!(
        read(
            "https://codeberg.org/team/repo",
            json!({"workflow_runs": []}),
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn runs_name_the_pr_of_their_repository_they_ran_for() -> Result<()> {
    let pull = |remote: &str, value| -> Result<Option<u64>> {
        let repo = ForgeRepo::parse(remote)?;
        let run = repo.kind().run(&repo, RunNumber::new(12), &value)?;
        Ok(run.pull.map(PullNumber::get))
    };
    // Forgejo names a PR run's branch as the PR, and its PR only in the event's
    // payload.
    let forgejo = |event: &str, payload: Value| {
        json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12, "prettyref": "#8",
            "event": event, "event_payload": payload.to_string(), "status": "running"}]})
    };
    let codeberg = "https://codeberg.org/team/repo";
    let opened = json!({"number": 8, "pull_request": {"number": 8}});
    assert_eq!(pull(codeberg, forgejo("pull_request", opened))?, Some(8));
    let issue = json!({"number": 3, "issue": {"number": 3}});
    assert_eq!(pull(codeberg, forgejo("issues", issue))?, None);
    // GitHub lists the PRs whose head the run ran on, also another
    // repository's, and also for a push's run.
    let github = |event: &str| {
        json!({"id": 12, "html_url": "https://github.com/team/repo/actions/runs/12",
        "head_branch": "topic", "event": event, "status": "in_progress", "pull_requests": [
            {"number": 4, "url": "https://api.github.com/repos/upstream/repo/pulls/4"},
            {"number": 9, "url": "https://api.github.com/repos/Team/Repo/pulls/9"}
        ]})
    };
    let repo = "https://github.com/team/repo";
    assert_eq!(pull(repo, github("pull_request"))?, Some(9));
    assert_eq!(pull(repo, github("push"))?, None);
    Ok(())
}

#[test]
fn a_run_on_a_forks_branch_is_told_from_one_on_this_repositorys() -> Result<()> {
    let fork = |remote: &str, value| -> Result<bool> {
        let repo = ForgeRepo::parse(remote)?;
        Ok(repo.kind().run(&repo, RunNumber::new(12), &value)?.fork)
    };
    // GitHub names the repository the run's head branch is in.
    let github = |head: &str| {
        json!({"id": 12, "html_url": "https://github.com/team/repo/actions/runs/12",
            "head_branch": "topic", "event": "pull_request", "status": "completed",
            "conclusion": "success", "head_repository": {"full_name": head}})
    };
    let repo = "https://github.com/team/repo";
    assert!(fork(repo, github("contributor/repo"))?);
    assert!(!fork(repo, github("Team/Repo"))?);
    // Forgejo names the PR's head and base repositories in the event's
    // payload, which only a PR event's run has.
    let forgejo = |head: &str| {
        let payload = json!({"number": 8, "pull_request": {"number": 8,
            "head": {"repo": {"full_name": head}}, "base": {"repo": {"full_name": "team/repo"}}}});
        json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12, "prettyref": "#8",
            "event": "pull_request", "event_payload": payload.to_string(), "status": "success"}]})
    };
    let codeberg = "https://codeberg.org/team/repo";
    assert!(fork(codeberg, forgejo("contributor/repo"))?);
    assert!(!fork(codeberg, forgejo("team/repo"))?);
    Ok(())
}

#[test]
fn a_forgejo_pr_run_reports_its_checks_on_the_head_its_payload_names() -> Result<()> {
    let repo = ForgeRepo::parse("https://codeberg.org/team/repo")?;
    let payload = json!({"number": 8, "pull_request": {"number": 8, "head": {"sha": "head"}}});
    let run = |trigger: &str| {
        json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12, "prettyref": "#8",
            "commit_sha": "base", "event": "pull_request", "trigger_event": trigger,
            "event_payload": payload.to_string(), "status": "failure"}]})
    };
    let read = |value| repo.kind().run(&repo, RunNumber::new(12), &value);
    let target = read(run("pull_request_target"))?;
    assert_eq!(
        (target.commit.as_ref(), target.pull_head.as_ref()),
        (Some(&CommitId::from("base")), Some(&CommitId::from("head")))
    );
    let pull = read(run("pull_request"))?;
    assert_eq!(pull.pull_head, Some(CommitId::from("head")));
    Ok(())
}

#[tokio::test]
async fn forgejo_reruns_each_failed_job_once_skipping_those_a_rerun_restarted() -> Result<()> {
    use std::sync::{Arc, Mutex};

    use crate::test_support::{Server, agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    let statuses = Arc::new(Mutex::new(vec![
        ("build", "success"),
        ("test", "failure"),
        ("deploy", "failure"),
        ("lint", "cancelled"),
    ]));
    let jobs = statuses.clone();
    let server = Server::start(move |request| {
        let mut jobs = jobs.lock().unwrap();
        if let Some(id) = request
            .line
            .strip_prefix("POST /api/v1/repos/team/repo/actions/jobs/")
            .and_then(|rest| rest.strip_suffix("/rerun"))
        {
            let index: usize = id.parse::<usize>().unwrap() - 1;
            jobs[index].1 = "waiting";
            if jobs[index].0 == "test" {
                jobs[2].1 = "blocked";
            }
            return (204, Vec::new(), Vec::new());
        }
        let listed: Vec<_> = jobs
            .iter()
            .enumerate()
            .map(|(index, (name, status))| {
                json!({"id": index + 1, "name": name, "run_id": 9, "status": status})
            })
            .collect();
        (200, Vec::new(), json!(listed).to_string().into())
    });
    let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    forgejo
        .act_on_run(&account, &run(9), CiAction::Rerun, true)
        .await?;
    let posts: Vec<_> = server
        .received()
        .into_iter()
        .map(|request| request.line)
        .filter(|line| line.starts_with("POST"))
        .collect();
    assert_eq!(
        posts,
        [
            "POST /api/v1/repos/team/repo/actions/jobs/2/rerun",
            "POST /api/v1/repos/team/repo/actions/jobs/4/rerun",
        ]
    );

    let rerun = forgejo
        .act_on_run(&account, &run(9), CiAction::Rerun, true)
        .await;
    assert!(rerun.is_err());
    Ok(())
}

/// The forge answered the cancel of a run with waiting jobs; `left` is the
/// status it keeps the second of them at.
async fn cancel_with_waiting_jobs(left: &'static str) -> Result<()> {
    use std::sync::{Arc, Mutex};

    use crate::test_support::{Server, agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    let statuses = Arc::new(Mutex::new([
        ("gate", "success"),
        ("rust", "waiting"),
        ("spec", "waiting"),
    ]));
    let jobs = statuses.clone();
    let server = Server::start(move |request| {
        let mut jobs = jobs.lock().unwrap();
        if request.line == "POST /api/v1/repos/team/repo/actions/runs/9/cancel" {
            jobs[1].1 = "cancelled";
            jobs[2].1 = left;
            return (204, Vec::new(), Vec::new());
        }
        let listed: Vec<_> = (jobs.iter().enumerate())
            .map(|(index, (name, status))| {
                json!({"id": index + 1, "name": name, "run_id": 9, "status": status})
            })
            .collect();
        (200, Vec::new(), json!(listed).to_string().into())
    });
    let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    let run = Run {
        url: "https://codeberg.org/team/repo/actions/runs/12".into(),
        state: JobState::Waiting,
        ..run(9)
    };
    let acted = forgejo.act_on_run(&account, &run, CiAction::Cancel, false);
    assert_eq!(acted.await?.action, CiAction::Cancel);
    forgejo.confirm_cancel(&account, &run).await
}

#[tokio::test]
async fn a_cancel_names_the_waiting_jobs_the_forge_left_unfinished() -> Result<()> {
    cancel_with_waiting_jobs("cancelled").await?;
    let error = cancel_with_waiting_jobs("waiting").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "the forge accepted the cancel of https://codeberg.org/team/repo/actions/runs/12 but left spec unfinished"
    );
    Ok(())
}

fn run_job(id: u64, name: &str, state: JobState, attempt: Option<u64>) -> RunJob {
    RunJob {
        id: JobId::new(id),
        name: name.into(),
        state,
        result: None,
        url: None,
        handle: None,
        attempt,
        started_at: None,
        finished_at: None,
    }
}

fn pull_run(checked: &str) -> Run {
    Run {
        url: "https://forge/runs/12".into(),
        commit: Some(checked.into()),
        pull: Some(PullNumber::new(8)),
        pull_head: Some(checked.into()),
        state: JobState::Failed,
        ..run(9)
    }
}

#[test]
fn failed_jobs_rerun_only_once_the_run_finished_on_its_prs_head() {
    let head = CommitId::from("abc");
    let stopped = [
        run_job(1, "gate", JobState::Finished, Some(1)),
        run_job(2, "rust", JobState::Cancelled, Some(1)),
    ];
    assert!(ensure_failed_rerun(&pull_run("abc"), &stopped, Some(&head)).is_ok());
    assert!(ensure_failed_rerun(&run(9), &stopped, None).is_ok());

    let running = [
        run_job(1, "gate", JobState::Running, Some(1)),
        run_job(2, "rust", JobState::Cancelled, Some(1)),
        run_job(3, "docs", JobState::Waiting, Some(1)),
    ];
    let error = ensure_failed_rerun(&pull_run("abc"), &running, Some(&head))
        .unwrap_err()
        .to_string();
    assert!(error.contains("gate, docs still running"), "{error}");
    let unfinished = Run {
        state: JobState::Running,
        ..pull_run("abc")
    };
    assert!(ensure_failed_rerun(&unfinished, &stopped, Some(&head)).is_err());

    let error = ensure_failed_rerun(&pull_run("def"), &stopped, Some(&head))
        .unwrap_err()
        .to_string();
    assert!(error.contains("older head"), "{error}");
    let target = Run {
        commit: Some("base".into()),
        ..pull_run("abc")
    };
    assert!(ensure_failed_rerun(&target, &stopped, Some(&head)).is_ok());
}

#[test]
fn a_rerun_job_still_stopped_at_its_attempt_was_not_restarted() {
    let rerun = |id, name: &str, attempt| Rerun {
        id: JobId::new(id),
        name: name.into(),
        attempt,
    };
    let reran = [rerun(1, "gate", Some(1)), rerun(2, "rust", Some(4))];
    let restarted = [
        run_job(1, "gate", JobState::Waiting, Some(2)),
        run_job(2, "rust", JobState::Failed, Some(5)),
    ];
    assert!(ensure_restarted(&reran, &restarted).is_ok());
    // A forge that reruns a job under a new ID leaves the old one stopped.
    assert!(ensure_restarted(&[rerun(7, "lint", None)], &restarted).is_ok());

    let ignored = [
        run_job(1, "gate", JobState::Waiting, Some(2)),
        run_job(2, "rust", JobState::Cancelled, Some(4)),
    ];
    let error = ensure_restarted(&reran, &ignored).unwrap_err().to_string();
    assert!(
        error.contains("rerun of rust but did not") && !error.contains("gate"),
        "{error}"
    );
    let unnumbered = [run_job(2, "rust", JobState::Cancelled, None)];
    assert!(ensure_restarted(&[rerun(2, "rust", None)], &unnumbered).is_err());
}

#[tokio::test]
async fn forgejo_fails_a_job_rerun_it_accepts_but_leaves_cancelled() -> Result<()> {
    use crate::test_support::{agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    let server = forgejo_run(
        "cancelled",
        vec![("gate", "success"), ("rust", "cancelled")],
    );
    let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    let failed = Run {
        state: JobState::Failed,
        ..run(9331)
    };
    let error = forgejo
        .act_on_run(&account, &failed, CiAction::Rerun, true)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("rerun of rust but did not restart"),
        "{error}"
    );
    assert_eq!(
        posts(&server),
        ["POST /api/v1/repos/team/repo/actions/jobs/2/rerun"]
    );
    Ok(())
}

#[tokio::test]
async fn forgejo_refuses_manual_failed_job_reruns_of_an_unfinished_run() -> Result<()> {
    use crate::test_support::{agent_on, repo_on};
    use shoal_forge_types::backends::ForgeKind;
    let server = forgejo_run("running", vec![("gate", "running"), ("rust", "cancelled")]);
    let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    let error = forgejo
        .act_on_run(&account, &run(9331), CiAction::Rerun, true)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("gate still running"), "{error}");
    assert!(posts(&server).is_empty());
    Ok(())
}

#[test]
fn only_a_run_the_forge_reports_successful_passes() -> Result<()> {
    let read = |remote: &str, value| -> Result<Run> {
        let repo = ForgeRepo::parse(remote)?;
        repo.kind().run(&repo, RunNumber::new(12), &value)
    };
    let gitlab = |status: &str| {
        json!({"id": 12, "web_url": "https://gitlab.com/team/repo/-/pipelines/12",
                "ref": "main", "tag": false, "status": status})
    };
    assert!(read("https://gitlab.com/team/repo", gitlab("success"))?.passed());
    for status in ["skipped", "manual"] {
        assert!(
            !read("https://gitlab.com/team/repo", gitlab(status))?.passed(),
            "{status}"
        );
    }
    let forgejo = |status: &str| {
        json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12, "prettyref": "main",
                "workflow_id": "ci.yml", "status": status}]})
    };
    assert!(read("https://codeberg.org/team/repo", forgejo("success"))?.passed());
    assert!(!read("https://codeberg.org/team/repo", forgejo("skipped"))?.passed());
    Ok(())
}

fn forgejo_run(
    run: &'static str,
    jobs: Vec<(&'static str, &'static str)>,
) -> crate::test_support::Server {
    crate::test_support::Server::start(move |request| {
        let body = if request.line.contains("/version") {
            json!({"version": "17.0.1+gitea-1.22.0"})
        } else if request.line.contains("/jobs?") || request.line.contains("/runs/9331/jobs") {
            let listed: Vec<_> = (jobs.iter().enumerate())
                .map(|(index, (name, status))| {
                    json!({"id": index + 1, "name": name, "run_id": 9331, "status": status})
                })
                .collect();
            json!(listed)
        } else if request.line.starts_with("POST") {
            return (204, Vec::new(), Vec::new());
        } else {
            json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12, "prettyref": "topic",
                    "workflow_id": "ci.yml", "commit_sha": "123", "status": run}]})
        };
        (200, Vec::new(), body.to_string().into())
    })
}

fn posts(server: &crate::test_support::Server) -> Vec<String> {
    (server.received().into_iter())
        .map(|request| request.line)
        .filter(|line| line.starts_with("POST"))
        .collect()
}
