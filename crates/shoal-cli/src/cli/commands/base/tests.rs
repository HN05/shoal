use super::*;
use std::path::Path;

fn comparing_with(reference: &str) -> Workspace {
    let mut workspace = shoal_protocol::test_support::workspace(
        "ui",
        "repo",
        "fix-login-ui",
        Path::new("/work/ui"),
    );
    let crate::model::Checkout::Created { base, .. } = &mut workspace.checkout else {
        unreachable!("the sample's worktree is created")
    };
    base.reference = Some(reference.into());
    workspace
}

#[test]
fn a_workspace_without_a_base_worktree_shows_the_branch_it_compares_with() {
    let workspace = comparing_with("refs/remotes/origin/release");
    assert_eq!(
        bases_text(&workspace),
        "Base branch: origin/release\nNo base worktree\n"
    );
}

#[test]
fn a_stacked_workspace_shows_its_base_branch_and_worktree() {
    let mut workspace = comparing_with("refs/heads/fix-login");
    let base: WrittenWorktree = serde_json::from_value(serde_json::json!({
        "branch": "fix-login",
        "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
        "number": 3,
        "path": "/work/fix-login",
        "writers": [{"id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96", "name": "fix-login", "number": 12}],
    }))
    .unwrap();
    workspace.base_worktree = Some(base);
    assert_eq!(
        bases_text(&workspace),
        "Base branch: fix-login\nBase worktree: 3 on fix-login, written by s12 fix-login\n"
    );
}
