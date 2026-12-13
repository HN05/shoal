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
