use super::*;
use crate::forge::items::{
    dependency::{BlockerChange, IssueBlocker},
    reference::ItemRef,
};

const REPO: &str = "https://forge.example/team/app";

fn item(path: &str) -> ItemRef {
    format!("{REPO}/{path}").parse().unwrap()
}

fn changed(path: &str, change: BlockerChange) -> IssueBlocker {
    IssueBlocker {
        blocker: item(path),
        change,
    }
}

#[test]
fn an_edit_of_blockers_alone_names_the_issue() {
    let edited = IssueEdited {
        item: None,
        sub_issues: None,
        blockers: Some(IssueBlockers {
            issue: item("issues/42"),
            blockers: vec![changed("issues/12", BlockerChange::Dependency)],
        }),
    };
    let text = edited.to_string();
    assert!(
        text.starts_with(&format!("Blockers of {REPO}/issues/42:")),
        "{text}"
    );
}

#[test]
fn an_edit_of_sub_issues_lists_those_the_issue_has_after() {
    let edited = |sub_issues: Vec<ItemRef>| IssueEdited {
        sub_issues: Some(SubIssueList {
            issue: item("issues/42"),
            sub_issues,
        }),
        ..IssueEdited::default()
    };
    assert_eq!(
        edited(vec![item("issues/12")]).to_string(),
        format!("Sub-issues of {REPO}/issues/42:\n- {REPO}/issues/12")
    );
    assert_eq!(
        edited(Vec::new()).to_string(),
        format!("{REPO}/issues/42 has no sub-issues")
    );
}
