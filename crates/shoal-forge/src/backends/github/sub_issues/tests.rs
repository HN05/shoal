use serde_json::json;

use crate::items::sub_issue::SubIssueRequests;
use crate::test_support::{agent_on, json_reply, repo_on, routed};
use shoal_forge_types::{backends::ForgeKind, numbers::IssueNumber};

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
