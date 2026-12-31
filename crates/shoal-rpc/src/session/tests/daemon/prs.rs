use super::*;

#[tokio::test]
async fn an_issue_is_refused_where_a_revert_takes_a_pr() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let issue = json!({"pr": "i7", "space": fixture.space()});
    let refused = user.call("shoal/prs/revert", issue).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

#[tokio::test]
async fn an_issue_is_refused_where_a_review_thread_takes_a_pr() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let issue = json!({"item": "i7", "post": 1, "space": fixture.space()});
    let refused = user.call("shoal/prs/review_thread", issue).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

async fn review_thread_forge(fixture: &Fixture) -> Server {
    let forge = Server::start(|request| {
        let path = request.line.split('?').next().unwrap();
        let body = match path {
            "GET /api/v3/user" => json!({"login": "shoal-user"}),
            "GET /api/v3/repos/team/repo/pulls/12" => json!({
                "number": 12, "title": "Fix", "state": "open", "body": "Fix the parser.",
                "head": {"ref": "topic"}, "base": {"ref": "main"},
            }),
            "GET /api/v3/repos/team/repo/issues/12/comments" => json!([]),
            "GET /api/v3/repos/team/repo/pulls/12/reviews" => json!([{
                "id": 3, "state": "COMMENTED", "user": {"login": "reviewer"},
            }]),
            "GET /api/v3/repos/team/repo/pulls/12/comments" => json!([{
                "id": 7, "pull_request_review_id": 3, "body": "Check empty input.",
                "path": "parser.rs", "line": 4,
            }]),
            "POST /api/graphql" => json!({"data": {"repository": {"pullRequest": {
                "reviewThreads": {"nodes": [{
                    "id": "thread", "isResolved": true,
                    "comments": {"nodes": [{"databaseId": 7}, {"databaseId": 9}]},
                }]},
            }}}}),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    serve_forge_as(fixture, forge, "github", "").await
}

#[tokio::test]
async fn a_review_comment_reads_its_thread() {
    let fixture = Fixture::start().await;
    let _forge = review_thread_forge(&fixture).await;
    let mut user = fixture.client(fixture.user()).await;

    let post = json!({"item": "pr12", "post": 2, "space": fixture.space()});
    let thread = user.result("shoal/prs/review_thread", post).await;

    conforms(&thread, "shoal/prs/review_thread");
    assert_eq!(thread["first"], "7", "{thread}");
    assert_eq!(thread["replies"], 1, "{thread}");
    assert_eq!(thread["resolved"], true, "{thread}");
}
