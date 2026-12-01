use serde_json::json;

use super::*;
use crate::{
    items::dependency::DependencyRequests,
    test_support::{Received, Reply, Server, agent_on, repo_on},
};
use shoal_forge_types::backends::ForgeKind;

fn reply(status: u16, body: Value) -> Reply {
    (status, Vec::new(), body.to_string().into_bytes())
}

/// A Forgejo repository `team/repo` on a server that answers with `answer`.
fn forge(answer: impl Fn(&Received) -> Reply + Send + Sync + 'static) -> (Server, ForgeRepo) {
    let server = Server::start(answer);
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    (server, repo)
}

/// What a request to `team/repo` asks for, after the repository.
fn asked(request: &Received) -> &str {
    let path = request
        .line
        .split_once("/repos/team/repo")
        .map_or("", |(_, path)| path);
    path.split_once('?').map_or(path, |(path, _)| path)
}

#[test]
fn listed_blockers_are_issues_and_prs_and_unreadable_ones_are_left_out() {
    let issue = json!({"number": 3, "state": "closed", "pull_request": null,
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
            open: false,
            id: None,
        })
    );
    let pull = listed(pull).unwrap();
    assert_eq!((pull.kind, pull.number, pull.open), (LinkKind::Pr, 5, true));
    assert_eq!(listed(hidden), None);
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
async fn a_repository_with_dependencies_off_lists_none() {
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
