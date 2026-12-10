use shoal_protocol::diffs::DiffDisplay;

use super::shown_elsewhere;
use crate::test_support::{git, repository};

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

#[tokio::test]
async fn directories_diff_by_their_files() {
    let root = tempfile::tempdir().unwrap();
    for (directory, contents) in [("old", "one\n"), ("new", "two\n")] {
        std::fs::create_dir(root.path().join(directory)).unwrap();
        std::fs::write(root.path().join(directory).join("SKILL.md"), contents).unwrap();
    }
    let diff = super::between_directories(root.path(), "old", "new")
        .await
        .unwrap();
    assert!(diff.contains("-one\n+two\n"), "{diff}");
    let same = super::between_directories(root.path(), "old", "old")
        .await
        .unwrap();
    assert_eq!(same, "");
}
