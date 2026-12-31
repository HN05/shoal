use std::sync::{Arc, Mutex};

use super::*;

/// A Forgejo 17 whose repository has one finished run of `ci.yml`, whose
/// one job `build` logged `compiled`, with each request's method and path
/// recorded in `requests`.
async fn ci_forge(fixture: &Fixture, requests: Arc<Mutex<Vec<String>>>) -> Server {
    let server = Server::start(move |request| {
        requests.lock().unwrap().push(request.line.clone());
        let (_, path) = request.line.split_once(' ').unwrap();
        let run = json!({
            "id": 9331,
            "index_in_repo": 2765,
            "status": "success",
            "workflow_id": "ci.yml",
            "prettyref": "topic",
        });
        if path.ends_with("/actions/jobs/41/logs") {
            return (200, Vec::new(), b"compiled\n".to_vec());
        }
        let job = json!({"id": 41, "name": "build", "status": "success"});
        let body = match path {
            "/api/v1/user" => json!({"login": "shoal-user"}),
            "/api/v1/version" => json!({"version": "17.0.1+gitea-1.22.0"}),
            _ if path.contains("/actions/runs?") => json!({"workflow_runs": [run]}),
            _ if path.ends_with("/actions/runs/9331/rerun") => json!({}),
            _ if path.ends_with("/actions/runs/9331/jobs") => json!([job]),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    serve_forge(fixture, server, "").await
}

#[tokio::test]
async fn runs_list_on_the_branch_a_request_names() {
    let fixture = Fixture::start().await;
    let requests = Arc::new(Mutex::new(Vec::new()));
    let _forge = ci_forge(&fixture, requests.clone()).await;
    let mut user = fixture.client(fixture.user()).await;

    let list = json!({"branch": "topic", "space": fixture.space()});
    let runs = user.result("shoal/ci/list", list).await;

    conforms(&runs, "shoal/ci/list");
    let url = runs[0]["url"].as_str().unwrap_or_default();
    assert!(url.ends_with("/team/repo/actions/runs/2765"), "{runs}");
    let requests = requests.lock().unwrap().join("\n");
    assert!(requests.contains("ref=refs%2Fheads%2Ftopic"), "{requests}");
}

#[tokio::test]
async fn a_run_selector_reruns_that_run() {
    let fixture = Fixture::start().await;
    let requests = Arc::new(Mutex::new(Vec::new()));
    let _forge = ci_forge(&fixture, requests.clone()).await;
    let mut user = fixture.client(fixture.user()).await;

    let rerun = json!({"run": "ci2765", "action": "rerun", "space": fixture.space()});
    let rerun = user.result("shoal/ci/act_on_run", rerun).await;

    conforms(&rerun, "shoal/ci/act_on_run");
    let requests = requests.lock().unwrap().join("\n");
    let posted = "POST /api/v1/repos/team/repo/actions/runs/9331/rerun";
    assert!(requests.contains(posted), "{requests}");
}

#[tokio::test]
async fn a_run_reads_with_its_jobs_and_a_job_log() {
    let fixture = Fixture::start().await;
    let requests = Arc::new(Mutex::new(Vec::new()));
    let _forge = ci_forge(&fixture, requests).await;
    let mut user = fixture.client(fixture.user()).await;
    let space = fixture.space();

    let run = json!({"run": "ci2765", "space": space});
    let read = user.result("shoal/ci/run", run.clone()).await;
    let jobs = user.result("shoal/ci/jobs", run).await;
    let log = json!({"run": "ci2765", "job": {"name": "build"}, "space": space});
    let log = user.result("shoal/ci/job_log", log).await;

    conforms(&read, "shoal/ci/run");
    assert_eq!(read["workflow"], "ci.yml", "{read}");
    conforms(&jobs, "shoal/ci/jobs");
    assert_eq!(jobs[0]["name"], "build", "{jobs}");
    conforms(&log, "shoal/ci/job_log");
    assert!(log.to_string().contains("compiled"), "{log}");
}

#[tokio::test]
async fn a_pr_is_refused_where_a_ci_run_belongs() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let rerun = json!({"run": "pr12", "action": "rerun", "space": fixture.space()});
    let refused = user.call("shoal/ci/act_on_run", rerun).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

#[tokio::test]
async fn an_approval_of_a_run_and_a_pr_is_refused() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let both = json!({"run": "ci7", "pr": "pr12", "space": fixture.space()});
    let refused = user.call("shoal/ci/approve", both).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

async fn failed_check_forge(fixture: &Fixture) -> Server {
    let forge = Server::start(|request| {
        let path = request.line.split('?').next().unwrap();
        let body = match path {
            "GET /api/v1/user" => json!({"login": "shoal-user"}),
            "GET /api/v1/version" => json!({"version": "17.0.1+gitea-1.22.0"}),
            "GET /api/v1/repos/team/repo/pulls/12" => json!({
                "number": 12, "title": "Fix", "state": "open",
                "head": {"ref": "topic", "sha": "abc"}, "base": {"ref": "main"},
            }),
            "GET /api/v1/repos/team/repo/commits/abc/statuses" => json!([{
                "context": "build", "status": "failure",
                "target_url": "/team/repo/actions/runs/2765/jobs/0",
            }]),
            "GET /api/v1/repos/team/repo/actions/runs" => json!({"workflow_runs": [{
                "id": 9331, "index_in_repo": 2765, "commit_sha": "abc",
            }]}),
            "GET /api/v1/repos/team/repo/actions/runs/9331/jobs" => json!([{
                "id": 41, "run_id": 9331, "name": "build", "status": "failure",
            }]),
            "GET /api/v1/repos/team/repo/actions/jobs/41/logs" => {
                return (200, Vec::new(), b"compiler error\n".to_vec());
            }
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    serve_forge(fixture, forge, "").await
}

#[tokio::test]
async fn a_check_log_defaults_to_the_spaces_assigned_pr() {
    let fixture = Fixture::start().await;
    let forge = failed_check_forge(&fixture).await;
    let mut user = fixture.client(fixture.user()).await;
    let link = json!({"item": "pr12", "relation": "assigned", "space": fixture.space()});
    user.result("shoal/items/link", link).await;

    let check = json!({"check": "build", "space": fixture.space()});
    let log = user.result("shoal/ci/check_log", check).await;

    conforms(&log, "shoal/ci/check_log");
    assert_eq!(
        log["url"],
        format!("http://{}/team/repo/pulls/12", forge.host),
        "{log}"
    );
    assert_eq!(log["name"], "build", "{log}");
    assert_eq!(log["text"], "compiler error\n", "{log}");
}
