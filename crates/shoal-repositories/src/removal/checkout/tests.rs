use std::path::PathBuf;

use serde_json::json;

use super::*;

fn repository() -> Repository {
    serde_json::from_value(json!({
        "id": "r1", "path": "/shoal/app/.checkout", "source": "https://forge/app",
        "number": 1, "last_used": 0, "name": "app", "workspaces_dir": "/shoal/app",
    }))
    .unwrap()
}

fn found() -> Vec<PathBuf> {
    vec![
        "/shoal/app/.checkout/.claude/worktrees/a".into(),
        "/elsewhere/b".into(),
    ]
}

#[test]
fn a_refusal_names_every_worktree_outside_shoal_and_the_force() {
    let error = ForeignWorktrees::Refuse
        .plan(&repository(), found())
        .unwrap_err()
        .to_string();
    for named in [
        "/shoal/app/.checkout/.claude/worktrees/a",
        "/elsewhere/b",
        "--force",
    ] {
        assert!(error.contains(named), "{error}");
    }
}

#[test]
fn a_checkout_without_worktrees_outside_shoal_passes_either_way() {
    for policy in [ForeignWorktrees::Refuse, ForeignWorktrees::Delete] {
        let deletion = policy.plan(&repository(), Vec::new()).unwrap();
        assert!(deletion.paths().is_empty());
    }
}

#[test]
fn a_forced_removal_deletes_each_worktree_outside_shoal() {
    let deletion = (ForeignWorktrees::Delete)
        .plan(&repository(), found())
        .unwrap();
    assert_eq!(deletion.paths(), found());
}

#[test]
fn a_forced_removal_refuses_a_worktree_that_holds_the_repository() {
    for holder in ["/shoal/app", "/shoal"] {
        let found = vec![PathBuf::from(holder)];
        let error = (ForeignWorktrees::Delete).plan(&repository(), found);
        assert!(error.is_err(), "{holder}");
    }
}

#[test]
fn only_a_forced_removal_goes_ahead_with_worktrees_outside_shoal() {
    let refused = ForeignWorktrees::forced(false).refusal(&repository(), &found());
    let refusal = refused.unwrap_or_default();
    assert!(refusal.contains("--force"), "{refusal}");
    assert_eq!(
        ForeignWorktrees::forced(true).refusal(&repository(), &found()),
        None
    );
}
