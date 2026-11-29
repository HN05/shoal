use shoal_core::test_support::repository;

use super::*;

#[tokio::test]
async fn a_failed_branch_check_does_not_claim_another_branch() {
    let root = tempfile::tempdir().unwrap();
    let path = repository(root.path(), "repo");
    let workspace = shoal_protocol::test_support::workspace("workspace", "repo", "main", &path);
    current_head(&workspace).await.unwrap();
    // A worktree whose Git directory is gone, as a linked one's can be.
    std::fs::remove_dir_all(workspace.path.join(".git")).unwrap();
    std::fs::write(workspace.path.join(".git"), "gitdir: missing\n").unwrap();
    assert!(current_head(&workspace).await.is_err());
}
