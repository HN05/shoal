use serde_json::json;

use super::*;
use crate::{
    items::dependency::DependencyRequests,
    test_support::{Received, Reply, Server, agent_on, repo_on},
};
use shoal_forge_types::{
    activity::view::DependentItem, backends::ForgeKind, items::dependency::Recorded,
};

fn reply(status: u16, body: Value) -> Reply {
    (status, Vec::new(), body.to_string().into_bytes())
}

/// A Forgejo repository `team/repo` on a server that answers with `answer`.
fn forge(answer: impl Fn(&Received) -> Reply + Send + Sync + 'static) -> (Server, ForgeRepo) {
    let server = Server::start(answer);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    (server, repo)
}

/// Issue 3 of `other/repo`, on `repo`'s forge.
fn blocker(repo: &ForgeRepo) -> ItemRef {
    let mut other = repo.clone();
    other.path = "other/repo".into();
    ItemRef::numbered(&other, LinkKind::Issue, 3).unwrap()
}

/// Issue 3 of `other/repo` as Forgejo lists it among blockers.
fn listed_blocker() -> Value {
    json!({"number": 3, "state": "open", "pull_request": null,
        "repository": {"full_name": "other/repo"}})
}

/// What a request to `team/repo` asks for, after the repository.
fn asked(request: &Received) -> &str {
    let path = request
        .line
        .split_once("/repos/team/repo")
        .map_or("", |(_, path)| path);
    path.split_once('?').map_or(path, |(path, _)| path)
}

/// The requests `server` received, as `METHOD path` lines.
fn lines(server: &Server) -> Vec<String> {
    server
        .received()
        .into_iter()
        .map(|request| request.line)
        .collect()
}

#[test]
fn listed_blockers_are_issues_and_prs_and_unreadable_ones_are_left_out() {
    let issue = json!({"number": 3, "state": "closed", "title": "Crash", "pull_request": null,
        "repository": {"full_name": "other/repo"}});
    let pull = json!({"number": 5, "state": "open", "pull_request": {"merged": false},
        "repository": {"full_name": "team/repo"}});
    let hidden = json!({"number": 0, "state": "open", "title": "HIDDEN", "repository": null});
    let listed = |value| listed(&value).unwrap();
    assert_eq!(
        listed(issue),
        Some(Listed {
            path: "other/repo".into(),
            kind: LinkKind::Issue,
            number: 3,
            title: "Crash".into(),
            open: false,
            id: None,
        })
    );
    let pull = listed(pull).unwrap();
    assert_eq!((pull.kind, pull.number, pull.open), (LinkKind::Pr, 5, true));
    assert_eq!(listed(hidden), None);
}

#[test]
fn a_dependency_names_its_blocker_by_repository_and_number() {
    let repo = ForgeRepo::on(
        ForgeKind::Forgejo,
        "forge.example".into(),
        "team/repo",
        "https",
    );
    let repo = repo.unwrap();
    let blocker = blocker(&repo);
    let number = IssueNumber::new(4);
    let request = dependency_request(HttpMethod::Delete, &repo, number, &blocker).unwrap();
    assert_eq!(request.method, HttpMethod::Delete);
    assert_eq!(request.endpoint, "repos/team/repo/issues/4/dependencies");
    assert_eq!(
        request.body,
        Some(json!({"index": 3, "owner": "other", "repo": "repo"}))
    );
}

#[test]
fn refusals_tell_cross_repository_links_from_other_failures() {
    let refusal = |status, message: &str| Refusal {
        status,
        message: message.into(),
    };
    let cross = refusal(400, "CrossRepositoryDependencies not enabled");
    assert_eq!(unrecordable(&cross), Some(Unrecordable::CrossRepository));
    assert_eq!(unrecordable(&refusal(404, "Not Found")), None);
    assert_eq!(unrecordable(&refusal(400, "invalid index")), None);
}

#[test]
fn a_repository_records_dependencies_only_with_its_own_issues_and_them_on() {
    let tracker =
        |on| json!({"has_issues": true, "internal_tracker": {"enable_issue_dependencies": on}});
    assert!(dependencies_on(&tracker(true)));
    assert!(!dependencies_on(&tracker(false)));
    assert!(!dependencies_on(
        &json!({"has_issues": false, "internal_tracker": {"enable_issue_dependencies": true}})
    ));
    assert!(!dependencies_on(
        &json!({"has_issues": true, "external_tracker": {}})
    ));
}

#[tokio::test]
async fn adding_a_recorded_blocker_sends_nothing() {
    let (server, repo) = forge(|_| reply(200, json!([listed_blocker()])));
    let account = agent_on(&server, "token");
    let blocker = blocker(&repo);
    let added = repo.add_issue_dependency(&account, IssueNumber::new(4), &blocker);
    assert_eq!(added.await.unwrap(), Ok(Recorded::Existing));
    let sent = lines(&server);
    assert!(sent.iter().all(|line| line.starts_with("GET ")), "{sent:?}");
}

#[tokio::test]
async fn adding_a_blocker_posts_it_to_the_issues_dependencies() {
    let (server, repo) = forge(|request| match request.line.starts_with("POST ") {
        true => reply(201, json!({"number": 4})),
        false => reply(200, json!([])),
    });
    let account = agent_on(&server, "token");
    let blocker = blocker(&repo);
    let added = repo.add_issue_dependency(&account, IssueNumber::new(4), &blocker);
    assert_eq!(added.await.unwrap(), Ok(Recorded::Added));
    let post = server
        .received()
        .into_iter()
        .find(|r| r.line.starts_with("POST "));
    let post = post.expect("no POST was sent");
    assert_eq!(asked(&post), "/issues/4/dependencies");
    let body: Value = serde_json::from_str(&post.body).unwrap();
    assert_eq!(body, json!({"index": 3, "owner": "other", "repo": "repo"}));
}

#[tokio::test]
async fn a_repository_with_dependencies_off_lists_none_and_refuses_them() {
    let (server, repo) = forge(|request| match asked(request) {
        "" => reply(
            200,
            json!({"has_issues": true,
            "internal_tracker": {"enable_issue_dependencies": false}}),
        ),
        _ => reply(404, json!({"message": "Not Found"})),
    });
    let account = agent_on(&server, "token");
    let number = IssueNumber::new(4);
    assert_eq!(repo.issue_dependencies(&account, number).await.unwrap(), []);
    let blocker = blocker(&repo);
    let added = repo.add_issue_dependency(&account, number, &blocker);
    assert_eq!(added.await.unwrap(), Err(Unrecordable::Disabled));
    let sent = lines(&server);
    assert!(
        sent.iter().any(|line| line.starts_with("POST ")),
        "{sent:?}"
    );
}

#[tokio::test]
async fn a_missing_issue_fails_where_dependencies_are_on() {
    let (server, repo) = forge(|request| match asked(request) {
        "" => reply(
            200,
            json!({"has_issues": true,
            "internal_tracker": {"enable_issue_dependencies": true}}),
        ),
        _ => reply(404, json!({"message": "Not Found"})),
    });
    let account = agent_on(&server, "token");
    let listed = repo.issue_dependencies(&account, IssueNumber::new(4)).await;
    let error = format!("{:#}", listed.unwrap_err());
    assert!(error.contains("HTTP 404"), "{error}");
}

#[tokio::test]
async fn dependents_list_the_blockers_and_the_blocked_issues_with_titles() {
    let (server, repo) = forge(|request| match asked(request) {
        "/issues/4/dependencies" => reply(200, json!([listed_blocker()])),
        "/issues/4/blocks" => reply(
            200,
            json!([{"number": 9, "state": "closed", "title": "Release",
                "pull_request": null, "repository": {"full_name": "team/repo"}}]),
        ),
        _ => reply(404, json!({"message": "Not Found"})),
    });
    let account = agent_on(&server, "token");
    let dependents = repo.issue_dependents(&account, IssueNumber::new(4)).await;
    let dependents = dependents.unwrap().expect("Forgejo records dependencies");
    let item = |item: &DependentItem| (item.url.number().get(), item.title.clone(), item.open);
    let blocked_by: Vec<_> = dependents.blocked_by.iter().map(item).collect();
    assert_eq!(blocked_by, [(3, String::new(), true)]);
    let blocks: Vec<_> = dependents.blocks.iter().map(item).collect();
    assert_eq!(blocks, [(9, "Release".to_owned(), false)]);
    assert_eq!(dependents.blocks[0].url.repository().path, "team/repo");
}
