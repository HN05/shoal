use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};

use super::issues;

fn item(kind: LinkKind, path: &str) -> ItemRef {
    ItemRef::parse_kind(kind, &format!("https://forge.example/team/app/{path}")).unwrap()
}

#[test]
fn only_an_issue_is_a_sub_issue() {
    let issue = item(LinkKind::Issue, "issues/12");
    assert_eq!(
        issues(vec![issue.clone()]).unwrap(),
        std::slice::from_ref(&issue)
    );
    let pr = item(LinkKind::Pr, "pulls/7");
    let refused = issues(vec![issue, pr]).unwrap_err().to_string();
    assert!(refused.contains("pulls/7 is no issue"), "{refused}");
}
