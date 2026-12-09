use serde_json::json;

use super::*;
use crate::{
    items::dependency::DependencyRequests,
    test_support::{Reply, Server, agent_on, repo_on},
};
use shoal_forge_types::{backends::ForgeKind, items::dependency::Recorded};

fn reply(status: u16, body: Value) -> Reply {
    (status, Vec::new(), body.to_string().into_bytes())
}

/// Item 3 of `other/repo`, on `repo`'s forge.
fn blocker(repo: &ForgeRepo) -> ItemRef {
    let mut other = repo.clone();
    other.path = "other/repo".into();
    ItemRef::numbered(&other, LinkKind::Issue, 3).unwrap()
}

#[test]
fn a_listed_blocker_keeps_the_id_that_removes_it() {
    let issue = json!({"id": 9001, "number": 3, "state": "open", "title": "Crash",
        "repository_url": "https://ghe.example/api/v3/repos/other/repo"});
    assert_eq!(
        listed(&issue).unwrap(),
        Listed {
            path: "other/repo".into(),
            kind: LinkKind::Issue,
            number: 3,
            title: "Crash".into(),
            open: true,
            id: Some(9001),
        }
    );
    let closed = json!({"id": 9002, "number": 4, "state": "closed",
        "repository_url": "https://api.github.com/repos/team/repo"});
    let closed = listed(&closed).unwrap();
    assert_eq!((closed.path.as_str(), closed.open), ("team/repo", false));
}

#[test]
fn an_added_blocker_is_named_by_its_id() {
    let repo = ForgeRepo::parse("https://github.com/team/repo").unwrap();
    let request = add_request(&repo, IssueNumber::new(4), 9001);
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(
        request.endpoint,
        "repos/team/repo/issues/4/dependencies/blocked_by"
    );
    assert_eq!(request.body, Some(json!({"issue_id": 9001})));
}

#[test]
fn refusals_tell_turned_off_issues_and_prs_from_other_failures() {
    let refusal = |status, message: &str| Refusal {
        status,
        message: message.into(),
    };
    assert_eq!(
        unrecordable(&refusal(410, "Issues are disabled for this repo")),
        Some(Unrecordable::Disabled)
    );
    assert_eq!(
        unrecordable(&refusal(422, "Target issue may only be an issue")),
        Some(Unrecordable::Kind(LinkKind::Pr))
    );
    assert_eq!(unrecordable(&refusal(422, "Validation Failed")), None);
}

#[tokio::test]
async fn adding_reads_the_blockers_id_and_refuses_a_pr_without_posting() {
    let server = Server::start(|request| match request.line.as_str() {
        line if line.starts_with("GET /api/v3/repos/team/repo/issues/4/dependencies") => {
            reply(200, json!([]))
        }
        "GET /api/v3/repos/other/repo/issues/3" => reply(200, json!({"id": 9001, "number": 3})),
        "GET /api/v3/repos/other/repo/issues/5" => {
            reply(200, json!({"id": 9005, "number": 5, "pull_request": {}}))
        }
        _ => reply(201, json!({"number": 4})),
    });
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let account = agent_on(&server, "token");
    let number = IssueNumber::new(4);
    let blocker = blocker(&repo);
    let added = repo.add_issue_dependency(&account, number, &blocker);
    assert_eq!(added.await.unwrap(), Ok(Recorded::Added));
    let post = server
        .received()
        .into_iter()
        .find(|r| r.line.starts_with("POST "));
    let post = post.expect("no POST was sent");
    let body: Value = serde_json::from_str(&post.body).unwrap();
    assert_eq!(body, json!({"issue_id": 9001}));

    // GitHub reads a PR's number as an issue's.
    let mut other = repo.clone();
    other.path = "other/repo".into();
    let pull = ItemRef::numbered(&other, LinkKind::Issue, 5).unwrap();
    let added = repo.add_issue_dependency(&account, number, &pull).await;
    assert_eq!(added.unwrap(), Err(Unrecordable::Kind(LinkKind::Pr)));
    let posts = (server.received().iter())
        .filter(|r| r.line.starts_with("POST "))
        .count();
    assert_eq!(posts, 1);
}

#[test]
fn a_blocker_is_an_issue_by_its_id_and_never_a_pr() {
    assert_eq!(
        blocking_id(&json!({"id": 9001, "number": 3})).unwrap(),
        Ok(9001)
    );
    let pull = json!({"id": 9005, "number": 5, "pull_request": {}});
    assert_eq!(
        blocking_id(&pull).unwrap(),
        Err(Unrecordable::Kind(LinkKind::Pr))
    );
}

#[tokio::test]
async fn a_repository_with_issues_off_lists_none_and_refuses_them() {
    let server = Server::start(|request| match request.line.as_str() {
        "GET /api/v3/repos/other/repo/issues/3" => reply(200, json!({"id": 9001, "number": 3})),
        _ => reply(410, json!({"message": "Issues are disabled for this repo"})),
    });
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let account = agent_on(&server, "token");
    let number = IssueNumber::new(4);
    assert_eq!(repo.issue_dependencies(&account, number).await.unwrap(), []);
    let blocker = blocker(&repo);
    let added = repo.add_issue_dependency(&account, number, &blocker).await;
    assert_eq!(added.unwrap(), Err(Unrecordable::Disabled));
}

#[tokio::test]
async fn the_issues_an_issue_blocks_are_listed_from_its_blocking_dependencies() {
    let server = Server::start(|request| match request.line.as_str() {
        line if line.starts_with("GET /api/v3/repos/team/repo/issues/4/dependencies/blocking") => {
            reply(
                200,
                json!([{"id": 9009, "number": 9, "state": "open", "title": "Release",
                "repository_url": "https://ghe.example/api/v3/repos/team/repo"}]),
            )
        }
        _ => reply(200, json!([])),
    });
    let repo = repo_on(&server, ForgeKind::GitHub, "team/repo");
    let account = agent_on(&server, "token");
    let dependents = repo.issue_dependents(&account, IssueNumber::new(4)).await;
    let dependents = dependents.unwrap().expect("GitHub records dependencies");
    assert!(dependents.blocked_by.is_empty());
    let blocks: Vec<_> = (dependents.blocks.iter())
        .map(|item| (item.url.number().get(), item.title.as_str()))
        .collect();
    assert_eq!(blocks, [(9, "Release")]);
}
