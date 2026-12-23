use std::sync::{Arc, Mutex};

use super::*;

/// A Forgejo 17 whose repository has one finished run of `ci.yml`, with
/// each request's method and path recorded in `requests`.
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
        let body = match path {
            "/api/v1/user" => json!({"login": "shoal-user"}),
            "/api/v1/version" => json!({"version": "17.0.1+gitea-1.22.0"}),
            _ if path.contains("/actions/runs?") => json!({"workflow_runs": [run]}),
            _ if path.ends_with("/actions/runs/9331/rerun") => json!({}),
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
