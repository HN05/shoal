use std::sync::Arc;

use super::*;

#[tokio::test]
async fn an_agents_reaction_on_a_post_shows_in_the_thread_until_removed() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;
    let thread = fixture.open_request(&mut user).await;
    let thread = selector(&thread);

    let react = json!({"thread": thread, "post": 1, "reaction": "eyes"});
    let reacted = agent.result("shoal/threads/react", react).await;
    let remove = json!({"thread": thread, "post": 1, "reaction": "eyes", "remove": true});
    let removed = agent.result("shoal/threads/react", remove).await;

    conforms(&reacted, "shoal/threads/react");
    let given = &reacted["posts"][0]["reactions"];
    assert_eq!(given[0]["reaction"], "eyes", "{reacted}");
    let left = removed["posts"][0]["reactions"].as_array();
    assert!(left.is_none_or(Vec::is_empty), "{removed}");
}

#[tokio::test]
async fn a_reaction_on_an_issue_reaches_its_forge() {
    let fixture = Fixture::start().await;
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let sent = requests.clone();
    let forge = Server::start(move |request| {
        sent.lock().unwrap().push(request.line.clone());
        let (method, path) = request.line.split_once(' ').unwrap();
        let body = match (method, path.split('?').next().unwrap_or_default()) {
            (_, "/api/v1/user") => json!({"login": "shoal-user"}),
            (_, "/api/v1/repos/team/repo/issues/7") => {
                json!({"number": 7, "title": "Bug", "state": "open", "assignees": []})
            }
            ("POST", "/api/v1/repos/team/repo/issues/7/reactions") => json!({"content": "+1"}),
            ("GET", "/api/v1/repos/team/repo/issues/7/reactions") => json!([]),
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    });
    let _forge = serve_forge(&fixture, forge, "").await;
    let mut user = fixture.client(fixture.user()).await;

    let react = json!({"item": "i7", "reaction": "+1", "space": fixture.space()});
    let reacted = user.result("shoal/items/react", react).await;

    conforms(&reacted, "shoal/items/react");
    let sent = requests.lock().unwrap().clone();
    let posted = "POST /api/v1/repos/team/repo/issues/7/reactions";
    assert!(sent.iter().any(|line| line == posted), "{sent:?}");
}
