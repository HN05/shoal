use serde_json::json;

use crate::items::sub_issue::{SubIssueEdit, SubIssueRequests};
use crate::test_support::{Server, agent_on, json_reply, repo_on, routed};
use shoal_forge_types::{
    backends::ForgeKind,
    items::{link::LinkKind, reference::ItemRef},
    numbers::IssueNumber,
};

#[tokio::test]
async fn github_reads_native_sub_issues_and_the_parent_by_graphql() {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/app/issues/1/sub_issues",
            json_reply(json!([
                {"number": 4, "html_url": "https://github.com/team/app/issues/4"},
                {"number": 2, "html_url": "https://github.com/other/lib/issues/2"},
            ])),
        ),
        (
            "POST",
            "/graphql",
            json_reply(json!({"data": {"repository": {"issue": {
                "parent": {"url": "https://github.com/team/app/issues/1"}}}}})),
        ),
    ]);
    let repo = repo_on(&server, ForgeKind::GitHub, "team/app");
    let account = agent_on(&server, "token");
    let children = repo
        .sub_issues(&account, IssueNumber::new(1))
        .await
        .unwrap();
    let urls: Vec<&str> = children.iter().map(|issue| issue.url()).collect();
    assert_eq!(
        urls,
        [
            "https://github.com/team/app/issues/4",
            "https://github.com/other/lib/issues/2"
        ]
    );
    let parents = repo
        .parent_issues(&account, IssueNumber::new(4))
        .await
        .unwrap();
    let urls: Vec<&str> = parents.iter().map(|issue| issue.url()).collect();
    assert_eq!(urls, ["https://github.com/team/app/issues/1"]);
    let query = (server.received().into_iter())
        .find(|request| request.line.starts_with("POST "))
        .unwrap();
    let body: serde_json::Value = serde_json::from_str(&query.body).unwrap();
    assert_eq!(
        body["variables"],
        json!({"owner": "team", "name": "app", "number": 4})
    );
}

#[test]
fn an_issue_without_a_parent_has_none() {
    let response = json!({"data": {"repository": {"issue": {"parent": null}}}});
    assert_eq!(super::parent(&response).unwrap(), None);
}

/// A GitHub server listing `listed` as issue 1's sub-issues, where issue 4
/// has the ID 99.
fn github(listed: impl Fn(&str) -> serde_json::Value + Send + Sync + 'static) -> Server {
    Server::start(move |received| {
        let get = received.line.starts_with("GET ");
        let reply = match (get, path(&received.line)) {
            (true, "/repos/team/app/issues/1/sub_issues") => {
                listed(received.header("host").unwrap_or_default())
            }
            (true, "/repos/team/app/issues/4") => json!({"id": 99, "number": 4}),
            _ => json!({}),
        };
        (200, Vec::new(), reply.to_string().into())
    })
}

/// The path of the request line `line` from its `/repos/`, past the API
/// root a host other than github.com serves under, without its query.
fn path(line: &str) -> &str {
    let target = line.split_whitespace().nth(1).unwrap_or_default();
    let target = target.split('?').next().unwrap_or_default();
    target.find("/repos/").map_or(target, |at| &target[at..])
}

fn sent(server: &Server, method: &str) -> Vec<(String, serde_json::Value)> {
    (server.received().into_iter())
        .filter(|request| request.line.starts_with(&format!("{method} ")))
        .map(|request| {
            let body = serde_json::from_str(&request.body).unwrap_or_default();
            (path(&request.line).to_owned(), body)
        })
        .collect()
}

#[tokio::test]
async fn github_adds_a_sub_issue_by_its_id_unless_it_has_it() {
    let server = github(|_| json!([]));
    let repo = repo_on(&server, ForgeKind::GitHub, "team/app");
    let account = agent_on(&server, "token");
    let child = ItemRef::numbered(&repo, LinkKind::Issue, 4).unwrap();
    let added = repo.add_sub_issue(&account, IssueNumber::new(1), &child);
    assert_eq!(added.await.unwrap(), SubIssueEdit::Recorded);
    assert_eq!(
        sent(&server, "POST"),
        [(
            "/repos/team/app/issues/1/sub_issues".to_owned(),
            json!({"sub_issue_id": 99})
        )]
    );
    let removed = repo.remove_sub_issue(&account, IssueNumber::new(1), &child);
    assert_eq!(removed.await.unwrap(), SubIssueEdit::Unchanged);
    assert!(sent(&server, "DELETE").is_empty());
}

#[tokio::test]
async fn github_removes_a_listed_sub_issue_by_its_id() {
    let server = github(|host| json!([{"html_url": format!("http://{host}/team/app/issues/4")}]));
    let repo = repo_on(&server, ForgeKind::GitHub, "team/app");
    let account = agent_on(&server, "token");
    let child = ItemRef::numbered(&repo, LinkKind::Issue, 4).unwrap();
    let removed = repo.remove_sub_issue(&account, IssueNumber::new(1), &child);
    assert_eq!(removed.await.unwrap(), SubIssueEdit::Recorded);
    assert_eq!(
        sent(&server, "DELETE"),
        [(
            "/repos/team/app/issues/1/sub_issue".to_owned(),
            json!({"sub_issue_id": 99})
        )]
    );
}
