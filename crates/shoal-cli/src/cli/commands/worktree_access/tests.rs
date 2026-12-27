use super::*;
use shoal_protocol::model::WorktreeAccessor;

fn worktree() -> WorktreeRef {
    serde_json::from_value(serde_json::json!(
        {"id": "wt", "number": 7, "path": "/work/fix-login", "branch": "fix-login"}
    ))
    .unwrap()
}

fn accessor(access: serde_json::Value) -> WorktreeAccessor {
    let mut fields = serde_json::json!({"id": "review", "number": 4, "name": "review"});
    fields
        .as_object_mut()
        .unwrap()
        .extend(access.as_object().unwrap().clone());
    serde_json::from_value(fields).unwrap()
}

#[test]
fn a_given_hold_names_its_reason() {
    let given = GivenAccess {
        worktree: worktree(),
        accessor: accessor(serde_json::json!({"access": "read", "hold": {"reason": "reviews it"}})),
    };
    assert_eq!(
        given_text(&given),
        "Space s4 review reads worktree 7 at /work/fix-login and holds it: reviews it."
    );
}

#[test]
fn a_release_of_the_last_hold_names_the_restore() {
    let text = released_text(
        &WorktreeSelector::Number(shoal_ids::worktree_ids::WorktreeNumber::new(7)),
        WorktreeRelease::Removed(WorktreeGoes::Now),
    );
    assert!(text.contains("removed it for every space"), "{text}");
    assert!(text.contains("shoal restore w7"), "{text}");
    let kept = released_text(
        &WorktreeSelector::Number(shoal_ids::worktree_ids::WorktreeNumber::new(7)),
        WorktreeRelease::Kept,
    );
    assert!(kept.contains("no longer has access"), "{kept}");
}

#[test]
fn the_listing_shows_each_space_below_its_worktree() {
    let listed = [ListedWorktree {
        worktree: worktree(),
        accessors: vec![
            accessor(
                serde_json::json!({"id": "fix", "number": 12, "name": "fix-login",
                "access": "write", "hold": {}, "works_there": true}),
            ),
            accessor(serde_json::json!({"access": "read", "hold": {"reason": "reviews it"}})),
        ],
    }];
    let lines = listing(&listed, Palette::stdout(true));
    assert_eq!(
        lines,
        [
            "w7 fix-login at /work/fix-login",
            "  s12 fix-login  writes, works there  holds",
            "  s4 review      reads                holds: reviews it",
        ]
    );
}
