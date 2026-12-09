use shoal_protocol::diffs::DiffDisplay;

use super::shown_elsewhere;
use crate::test_support::{git, repository};

/// What `shown_elsewhere` writes of the uncommitted change in `repo`.
async fn shown(repo: &std::path::Path, patch: bool) -> String {
    let display = DiffDisplay {
        patch,
        ..DiffDisplay::default()
    };
    let output = shown_elsewhere(repo, "HEAD", display)
        .output()
        .await
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[tokio::test]
async fn a_patch_leaves_out_the_repositorys_external_diff_tool_and_prefixes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    std::fs::write(repo.join("tracked"), "changed\n").unwrap();
    git(&repo, &["config", "diff.external", "echo external tool"]);
    git(&repo, &["config", "diff.mnemonicPrefix", "true"]);
    let shown_by_tool = shown(&repo, false).await;
    assert!(
        shown_by_tool.starts_with("external tool"),
        "{shown_by_tool}"
    );
    let patch = shown(&repo, true).await;
    assert!(
        patch.starts_with("diff --git a/tracked b/tracked"),
        "{patch}"
    );
    assert!(patch.contains("\n+++ b/tracked\n"), "{patch}");
}
