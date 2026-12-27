use super::*;

#[test]
fn a_dry_run_names_who_holds_each_worktree_and_why() {
    let cleanup = ManualCleanup {
        dry_run: true,
        worktrees: serde_json::from_value(serde_json::json!([{
            "worktree": {"id": "wt", "number": 7, "path": "/work/fix-login", "branch": "fix-login"},
            "accessors": [
                {"id": "review", "number": 4, "name": "review", "access": "read",
                    "hold": {"reason": "reviews it"}},
            ],
        }]))
        .unwrap(),
        ..ManualCleanup::default()
    };
    assert_eq!(
        held(&cleanup, Palette::stdout(true)),
        [
            "Worktrees kept by holds:",
            "  w7 fix-login at /work/fix-login",
            "    s4 review  reads  holds: reviews it",
        ]
    );
    assert!(held(&ManualCleanup::default(), Palette::stdout(true)).is_empty());
}
