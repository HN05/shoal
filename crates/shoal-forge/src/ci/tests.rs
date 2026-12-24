use super::*;
use shoal_forge_types::backends::{forgejo::Forgejo, github::GitHub, gitlab::GitLab};

fn job(name: &str, state: JobState, location: Option<Location>) -> Job {
    Job {
        name: name.into(),
        state,
        location,
    }
}

fn github(run: u64, job: u64) -> Option<Location> {
    Some(Location::GitHub {
        run: RunId::new(run),
        job: JobId::new(job),
    })
}

fn names(jobs: Vec<Job>) -> Vec<String> {
    jobs.into_iter().map(|job| job.name).collect()
}

#[test]
fn actions_select_named_checks_in_their_state_or_every_ci_job() {
    let gitlab = Some(Location::GitLab { job: JobId::new(1) });
    let jobs = [
        job("rust", JobState::Failed, gitlab),
        job("docs", JobState::Running, gitlab),
        job("lint", JobState::Finished, gitlab),
        job("rust", JobState::Finished, gitlab),
        job("external", JobState::Failed, None),
        job("audit", JobState::Waiting, gitlab),
    ];
    assert_eq!(
        names(select(&GitLab, &jobs, CiAction::Rerun, &[]).unwrap()),
        ["rust"]
    );
    assert_eq!(
        names(select(&GitLab, &jobs, CiAction::Cancel, &[]).unwrap()),
        ["docs", "audit"]
    );
    assert_eq!(
        names(select(&GitLab, &jobs, CiAction::Rerun, &["rust".into()]).unwrap()),
        ["rust"]
    );
    assert!(select(&GitLab, &jobs, CiAction::Rerun, &["lint".into()]).is_err());
    assert!(select(&GitLab, &jobs, CiAction::Cancel, &["other".into()]).is_err());
    assert!(select(&GitLab, &jobs, CiAction::Rerun, &["external".into()]).is_err());
    assert!(select(&GitLab, &jobs[2..5], CiAction::Rerun, &[]).is_err());
}

#[test]
fn github_reruns_several_failed_jobs_of_a_run_together() {
    let jobs = [
        job("rust", JobState::Failed, github(1, 11)),
        job("docs", JobState::Failed, github(1, 12)),
        job("lint", JobState::Failed, github(1, 13)),
        job("fmt", JobState::Failed, github(2, 21)),
        job("test", JobState::Running, github(3, 31)),
        job("build", JobState::Failed, github(3, 32)),
    ];
    let post = |endpoint: &str| Operation::Post(endpoint.into());
    let selected = [jobs[0].clone(), jobs[1].clone(), jobs[3].clone()];
    let (planned, checks) = operations(&GitHub, &jobs, &selected, CiAction::Rerun).unwrap();
    assert_eq!(
        planned,
        [
            post("actions/runs/1/rerun-failed-jobs"),
            post("actions/jobs/21/rerun")
        ]
    );
    assert_eq!(checks, ["rust", "docs", "lint", "fmt"]);
    let repeated = select(
        &GitHub,
        &jobs,
        CiAction::Rerun,
        &["rust".into(), "rust".into()],
    )
    .unwrap();
    let (planned, checks) = operations(&GitHub, &jobs, &repeated, CiAction::Rerun).unwrap();
    assert_eq!(planned, [post("actions/jobs/11/rerun")]);
    assert_eq!(checks, ["rust"]);
    let (planned, _) = operations(&GitHub, &jobs, &jobs[4..5], CiAction::Cancel).unwrap();
    assert_eq!(planned, [post("actions/runs/3/cancel")]);
    assert!(operations(&GitHub, &jobs, &jobs[5..], CiAction::Rerun).is_err());
    let waiting = [
        job("test", JobState::Waiting, github(3, 31)),
        jobs[5].clone(),
    ];
    assert!(operations(&GitHub, &waiting, &waiting[1..], CiAction::Rerun).is_err());
}

#[test]
fn forgejo_reruns_one_failed_job_alone_and_several_of_a_run_with_the_run() {
    let forgejo = |run_number, job_index| {
        Some(Location::Forgejo {
            run_number,
            job_index,
        })
    };
    let jobs = [
        job("rust", JobState::Failed, forgejo(RunNumber::new(1), 0)),
        job("docs", JobState::Failed, forgejo(RunNumber::new(1), 1)),
        job("lint", JobState::Finished, forgejo(RunNumber::new(1), 2)),
        job("fmt", JobState::Failed, forgejo(RunNumber::new(2), 0)),
        job("test", JobState::Running, forgejo(RunNumber::new(3), 0)),
        job("build", JobState::Failed, forgejo(RunNumber::new(3), 1)),
        job("audit", JobState::Failed, forgejo(RunNumber::new(3), 2)),
    ];
    let run = |run_number, action| Operation::ForgejoRun { run_number, action };
    let rerun_job = |run_number, job_index| Operation::RerunForgejoJob {
        run_number,
        job_index,
    };
    let selected = [jobs[0].clone(), jobs[1].clone(), jobs[3].clone()];
    let (planned, checks) = operations(&Forgejo, &jobs, &selected, CiAction::Rerun).unwrap();
    assert_eq!(
        planned,
        [
            run(RunNumber::new(1), CiAction::Rerun),
            rerun_job(RunNumber::new(2), 0)
        ]
    );
    assert_eq!(checks, ["rust", "docs", "lint", "fmt"]);
    let (planned, checks) = operations(&Forgejo, &jobs, &jobs[5..6], CiAction::Rerun).unwrap();
    assert_eq!(planned, [rerun_job(RunNumber::new(3), 1)]);
    assert_eq!(checks, ["build"]);
    assert!(operations(&Forgejo, &jobs, &jobs[5..], CiAction::Rerun).is_err());
    let (planned, _) = operations(&Forgejo, &jobs, &jobs[4..5], CiAction::Cancel).unwrap();
    assert_eq!(planned, [run(RunNumber::new(3), CiAction::Cancel)]);
}

#[test]
fn check_urls_locate_jobs_only_in_the_repository() {
    let github = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    assert_eq!(
        github.locate("https://github.com/team/repo/actions/runs/12/job/34"),
        Some(Location::GitHub {
            run: RunId::new(12),
            job: JobId::new(34)
        })
    );
    for target in [
        "https://github.com/other/repo/actions/runs/12/job/34",
        "https://github.com/team/repo/actions/runs/12",
        "https://github.com/team/repo/actions/runs/0/job/34",
        "https://checks.example/team/repo/actions/runs/12/job/34",
        "",
    ] {
        assert_eq!(github.locate(target), None, "{target}");
    }
    let gitlab = ForgeRepo::parse("http://gitlab.com/group/sub/repo").unwrap();
    assert_eq!(
        gitlab.locate("https://gitlab.com/group/sub/repo/-/jobs/56"),
        Some(Location::GitLab {
            job: JobId::new(56)
        })
    );
    for target in [
        "https://gitlab.com/group/repo/-/jobs/56",
        "https://gitlab.com/group/sub/repo/-/pipelines/56",
        "https://gitlab.com/group/sub/repo/-/jobs/56/retry",
    ] {
        assert_eq!(gitlab.locate(target), None, "{target}");
    }
    let forgejo = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    assert_eq!(
        forgejo.locate("/team/repo/actions/runs/2765/jobs/1"),
        Some(Location::Forgejo {
            run_number: RunNumber::new(2765),
            job_index: 1
        })
    );
    assert_eq!(forgejo.locate("https://ci.example/build/1"), None);
}

#[test]
fn a_check_named_by_two_forms_is_selected_once() {
    let location = Some(Location::Forgejo {
        run_number: RunNumber::new(1),
        job_index: 0,
    });
    let jobs = [job("ci / rust (pull_request)", JobState::Failed, location)];
    let given = ["rust".into(), "ci / rust (pull_request)".into()];
    let selected = select(&Forgejo, &jobs, CiAction::Rerun, &given).unwrap();
    assert_eq!(names(selected), ["ci / rust (pull_request)"]);
}

#[tokio::test]
async fn a_check_rerun_forgejo_accepts_but_leaves_at_its_attempt_fails() {
    use crate::test_support::{Server, agent_on, repo_on};
    use serde_json::json;
    use shoal_forge_types::backends::ForgeKind;
    let server = Server::start(|request| {
        let body = if request.line.contains("/runs/9331/jobs") {
            json!([{"id": 2, "name": "rust", "run_id": 9331, "status": "cancelled",
                "attempt": 2}])
        } else {
            json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12,
                "prettyref": "topic", "workflow_id": "ci.yml", "status": "cancelled"}]})
        };
        (200, Vec::new(), body.to_string().into())
    });
    let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    let restart = |attempt| Restart {
        run: RunNumber::new(12),
        job: Rerun {
            id: JobId::new(2),
            name: "rust".into(),
            attempt: Some(attempt),
        },
    };
    let error = (forgejo.ensure_restarts(&account, &[restart(2)]).await)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("rerun of rust but did not restart"),
        "{error}"
    );
    assert!(
        forgejo
            .ensure_restarts(&account, &[restart(1)])
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_check_cancel_names_the_jobs_forgejo_left_waiting() {
    use crate::test_support::{Server, agent_on, repo_on};
    use serde_json::json;
    use shoal_forge_types::backends::ForgeKind;
    let server = Server::start(|request| {
        let body = if request.line.contains("/runs/9331/jobs") {
            json!([
                {"id": 1, "name": "gate", "run_id": 9331, "status": "success"},
                {"id": 2, "name": "rust", "run_id": 9331, "status": "waiting"},
                {"id": 3, "name": "spec", "run_id": 9331, "status": "cancelled"}
            ])
        } else {
            json!({"workflow_runs": [{"id": 9331, "index_in_repo": 12,
                "prettyref": "topic", "workflow_id": "ci.yml", "status": "cancelled"}]})
        };
        (200, Vec::new(), body.to_string().into())
    });
    let forgejo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let account = agent_on(&server, "agent");
    let error = (forgejo
        .ensure_cancels(&account, &[RunNumber::new(12)])
        .await)
        .unwrap_err()
        .to_string();
    assert!(error.ends_with("but left rust unfinished"), "{error}");
}
