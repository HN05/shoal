use super::*;
use crate::forge::items::{dependency::Unrecordable, link::LinkKind, reference::ItemRef};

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
fn each_blocker_says_where_it_was_recorded() {
    let blockers = [
        changed("issues/12", BlockerChange::Dependency),
        changed("issues/13", BlockerChange::Existing),
        changed(
            "pulls/14",
            BlockerChange::Line {
                reason: Unrecordable::Kind(LinkKind::Pr),
            },
        ),
    ];
    let lines = blocker_lines(&blockers);
    assert!(
        lines[0].starts_with(&format!("- {REPO}/issues/12: recorded")),
        "{lines:?}"
    );
    assert!(lines[1].contains("already recorded"), "{lines:?}");
    assert!(lines[2].contains("Blocked by section"), "{lines:?}");
}

#[test]
fn a_removal_says_what_went() {
    let removed = |dependency, line| BlockerChange::Removed { dependency, line };
    let blockers = [
        changed("issues/12", removed(true, true)),
        changed("issues/12", removed(true, false)),
        changed("issues/12", removed(false, true)),
        changed("issues/12", removed(false, false)),
    ];
    let lines = blocker_lines(&blockers);
    let ends: Vec<_> = lines
        .iter()
        .map(|line| line.rsplit(": ").next().unwrap())
        .collect();
    assert_eq!(
        ends,
        [
            "removed its dependency and line",
            "removed its dependency",
            "removed its line",
            "not recorded as a blocker",
        ]
    );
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
