use std::sync::{Arc, Mutex};

use super::*;

/// A Forgejo whose repository has one finished run of `ci.yml`, with each
/// request's method and path recorded in `requests`.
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
            _ if path.contains("/actions/runs?") => json!({"workflow_runs": [run]}),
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
