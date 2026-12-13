use super::*;
use crate::test_support::{Server, agent_on, repo_on};
use serde_json::json;

const UPDATED: &str = "2026-12-10T20:10:00Z";

#[tokio::test]
async fn changed_items_include_later_pages_and_edited_pr_comments() -> Result<()> {
    let server = Server::start(|request| {
        let line = &request.line;
        let row = |n| json!({"number":n,"updated_at":UPDATED});
        let body = if line.contains("issues?state=all&since=") {
            if line.ends_with("&page=1") {
                Value::Array((1..=50).map(row).collect())
            } else {
                json!([row(51)])
            }
        } else if line.contains("issues/comments?since=") {
            json!([{"id":1,"issue_url":"","pull_request_url":"https://forge/team/repo/pulls/77","updated_at":UPDATED}])
        } else {
            return (400, vec![], vec![]);
        };
        (200, vec![], body.to_string().into())
    });
    let repo = repo_on(&server, ForgeKind::Forgejo, "team/repo");
    let changes = repo
        .changes_since(&agent_on(&server, "reader"), UnixTime::EPOCH, true)
        .await?;
    for n in [1, 51, 77] {
        let pull = ItemNumber::Pr(PullNumber::new(n));
        assert!(changes.changed(pull, None), "{n}");
        assert!(!changes.changed(pull, Some(&changes)), "{n}");
    }
    assert!(!changes.changed(ItemNumber::Issue(IssueNumber::new(52)), None));
    Ok(())
}

#[test]
fn an_issue_change_leaves_a_separately_numbered_pr_alone() -> Result<()> {
    let repo = ForgeRepo::parse("https://gitlab.com/team/repo")?;
    let mut changes = Changes::default();
    let [issue, pull] = shared_numbers(7);
    let row = json!({"iid":7, "updated_at": UPDATED});
    changes.record(&repo, Source::Issues, &row)?;
    assert!(changes.changed(issue, None));
    assert!(!changes.changed(pull, None));
    assert!(
        changes
            .record(&repo, Source::Pulls, &json!({"iid":7}))
            .is_err()
    );
    Ok(())
}
