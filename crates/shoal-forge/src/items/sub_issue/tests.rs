use serde_json::json;

use super::*;
use crate::test_support::{agent_on, json_reply, repo_on, routed};

#[tokio::test]
async fn a_forge_without_native_sub_issues_keeps_them_in_the_parents_section() {
    let server = routed(vec![
        (
            "GET",
            "/repos/team/app/issues/4/timeline?limit=50&page=1",
            json_reply(json!([
                {"type": "issue_ref", "ref_issue": {"number": 2, "repository": {"full_name": "team/app"}}},
                {"type": "comment_ref", "ref_issue": {"number": 3, "repository": {"full_name": "team/app"}}},
                {"type": "issue_ref", "ref_issue": {"number": 5, "pull_request": {},
                    "repository": {"full_name": "team/app"}}},
            ])),
        ),
        (
            "GET",
            "/repos/team/app/issues/4/timeline?limit=50&page=2",
            json_reply(json!([
                {"type": "issue_ref", "ref_issue": {"number": 1, "repository": {"full_name": "team/app"}}},
            ])),
        ),
        (
            "GET",
            "/repos/team/app/issues/1",
            json_reply(json!({"number": 1, "title": "Epic", "state": "open",
                "body": "## Sub-issues\n\n- #4\n- #6"})),
        ),
        (
            "GET",
            "/repos/team/app/issues/2",
            json_reply(json!({"number": 2, "title": "Mentions", "state": "open",
                "body": "Related to #4."})),
        ),
    ]);
    let host = server.host.clone();
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/app");
    let account = agent_on(&server, "token");
    let parents = repo
        .parent_issues(&account, IssueNumber::new(4))
        .await
        .unwrap();
    let urls: Vec<&str> = parents.iter().map(ItemRef::url).collect();
    assert_eq!(urls, [format!("http://{host}/team/app/issues/1")]);

    let children = repo
        .sub_issues(&account, IssueNumber::new(1))
        .await
        .unwrap();
    let numbers: Vec<u64> = children.iter().map(|issue| issue.number().get()).collect();
    assert_eq!(numbers, [4, 6]);

    let child = |number| ItemRef::numbered(&repo, LinkKind::Issue, number).unwrap();
    let edit = |edit: Result<SubIssueEdit>| edit.unwrap();
    assert_eq!(
        edit(
            repo.add_sub_issue(&account, IssueNumber::new(1), &child(7))
                .await
        ),
        SubIssueEdit::Body("## Sub-issues\n\n- #4\n- #6\n- #7".into())
    );
    assert_eq!(
        edit(
            repo.add_sub_issue(&account, IssueNumber::new(1), &child(4))
                .await
        ),
        SubIssueEdit::Unchanged
    );
    assert_eq!(
        edit(
            repo.remove_sub_issue(&account, IssueNumber::new(1), &child(6))
                .await
        ),
        SubIssueEdit::Body("## Sub-issues\n\n- #4".into())
    );
}
