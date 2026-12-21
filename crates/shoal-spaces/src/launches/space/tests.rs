use crate::launches::space::closed;
use shoal_forge::items::issue::ClosedIssue;

#[test]
fn a_closed_issue_is_told_apart_from_an_unread_one() {
    let refusal = anyhow::anyhow!(ClosedIssue).context("read issue 316");
    assert!(closed(&refusal));
    assert!(!closed(&anyhow::anyhow!("forge unreachable")));
}
