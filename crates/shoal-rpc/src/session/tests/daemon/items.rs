use super::*;

async fn items_forge(fixture: &Fixture) -> Server {
    let forge = Server::start(|request| {
        let path = request.line.split('?').next().unwrap();
        let body =
            match path {
                "GET /api/v1/user" => json!({"login": "shoal-user"}),
                "GET /api/v1/repos/team/repo/issues/7"
                | "GET /api/v1/repos/other/repo/issues/7" => json!({
                    "number": 7, "title": "Bug", "body": "It breaks.", "state": "open",
                    "assignees": [], "user": {"login": "author"},
                }),
                "GET /api/v1/repos/team/repo/issues/7/comments" => json!([{
                    "id": 3, "body": "Seen it too.", "user": {"login": "reviewer"},
                }]),
                "GET /api/v1/repos/team/repo/issues/8" => json!({
                    "number": 8, "title": "Second bug", "state": "open",
                }),
                "GET /api/v1/repos/team/repo/pulls/12"
                | "GET /api/v1/repos/other/repo/pulls/12" => json!({
                    "number": 12, "title": "Fix", "state": "closed",
                    "head": {"ref": "topic"}, "base": {"ref": "main"},
                }),
                _ => return (404, Vec::new(), Vec::new()),
            };
        (200, Vec::new(), body.to_string().into())
    });
    serve_forge(fixture, forge, "").await
}

#[tokio::test]
async fn an_issue_reads_from_its_forge_with_its_comments() {
    let fixture = Fixture::start().await;
    let _forge = items_forge(&fixture).await;
    let mut user = fixture.client(fixture.user()).await;

    let view = json!({"items": {"kind": "one", "item": "i7"}, "space": fixture.space()});
    let viewed = user.result("shoal/items/view", view).await;

    conforms(&viewed, "shoal/items/view");
    let issue = &viewed["views"][0];
    assert_eq!(issue["body"], "It breaks.", "{viewed}");
    assert_eq!(issue["comments"][0]["body"], "Seen it too.", "{viewed}");
}

fn selected_urls(viewed: &Value) -> Vec<&str> {
    let items = viewed["items"].as_array().unwrap();
    let mut urls: Vec<_> = items
        .iter()
        .map(|item| item["url"].as_str().unwrap())
        .collect();
    urls.sort_unstable();
    urls
}

#[tokio::test]
async fn a_view_reads_all_linked_items_or_every_item_of_one_kind() {
    let fixture = Fixture::start().await;
    let forge = items_forge(&fixture).await;
    let mut user = fixture.client(fixture.user()).await;
    let space = fixture.space();
    for item in ["i7", "i8", "pr12"] {
        let link = json!({"item": item, "relation": "opened", "space": space});
        user.result("shoal/items/link", link).await;
    }

    let mut params = json!({"space": space, "comments": false});
    let all = user.result("shoal/items/view", params.clone()).await;
    params["items"] = json!({"kind": "every", "of": "issue"});
    let issues = user.result("shoal/items/view", params).await;

    conforms(&all, "shoal/items/view");
    conforms(&issues, "shoal/items/view");
    let repo = format!("http://{}/team/repo", forge.host);
    let first = format!("{repo}/issues/7");
    let second = format!("{repo}/issues/8");
    let pull = format!("{repo}/pulls/12");
    assert_eq!(
        selected_urls(&all),
        [first.as_str(), second.as_str(), pull.as_str()],
        "{all}"
    );
    assert_eq!(
        selected_urls(&issues),
        [first.as_str(), second.as_str()],
        "{issues}"
    );
}

#[tokio::test]
async fn an_unqualified_item_uses_the_requested_repository() {
    let fixture = Fixture::start().await;
    let forge = items_forge(&fixture).await;
    let mut user = fixture.client(fixture.user()).await;

    for (item, path) in [
        ("i7", "issues/7"),
        ("pr12", "pulls/12"),
        ("ci7", "actions/runs/7"),
    ] {
        let view = json!({
            "items": {"kind": "one", "item": item},
            "repository": "other/repo", "space": fixture.space(), "comments": false,
        });
        let viewed = user.result("shoal/items/view", view).await;

        conforms(&viewed, "shoal/items/view");
        let url = format!("http://{}/other/repo/{path}", forge.host);
        assert_eq!(selected_urls(&viewed), [url.as_str()], "{viewed}");
    }
}

#[tokio::test]
async fn an_item_view_refuses_mixed_selections_and_kindless_numbers() {
    let mut user = Client::unconnected();
    user.initialize().await;

    for params in [
        json!({"item": "i7", "of": "pr"}),
        json!({"items": {"kind": "one", "item": "i7", "of": "pr"}}),
        json!({"items": {"kind": "every", "of": "issue", "item": "i7"}}),
    ] {
        let refused = user.call("shoal/items/view", params).await;
        assert_eq!(error_code(&refused).0, codes::INVALID_PARAMS, "{refused}");
    }

    let kindless = json!({"items": {"kind": "one", "item": "7"}});
    let refused = user.call("shoal/items/view", kindless).await;
    assert_eq!(error_code(&refused).1, Some("invalid_target"), "{refused}");
}
