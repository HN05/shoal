use std::fs;

use super::*;
use crate::test_support::{commit, git, repository_with};

fn head(repo: &Path) -> String {
    git(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

#[tokio::test]
async fn trial_merges_take_attributes_from_the_target_not_the_worktree() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("joined", "x\n")]);
    git(&repo, &["switch", "-q", "-c", "side"]);
    fs::write(repo.join("joined"), "x\nside\n").unwrap();
    commit(&repo, "joined");
    let side = head(&repo);
    git(&repo, &["switch", "-q", "main"]);
    fs::write(repo.join(".gitattributes"), "joined merge=union\n").unwrap();
    commit(&repo, ".gitattributes");
    fs::write(repo.join("joined"), "x\nmain\n").unwrap();
    commit(&repo, "joined");
    let target = head(&repo);
    let worktree = root.path().join("side");
    let path = worktree.to_str().unwrap();
    git(&repo, &["worktree", "add", "-q", path, "side"]);

    let merged = merged_tree(&worktree, &target, &side).await.unwrap();

    assert!(merged.is_some(), "the target's merge=union resolves joined");
}

#[tokio::test]
async fn trial_merges_merge_an_external_drivers_files_as_text_without_running_it() {
    let root = tempfile::tempdir().unwrap();
    let files = [
        (".gitattributes", "driven merge=record=1\n"),
        ("driven", "1\n2\n3\n4\n5\n"),
    ];
    let repo = repository_with(root.path(), "repo", &files);
    let ran = root.path().join("ran");
    let driver = format!("touch '{}'; exit 1", ran.display());
    git(&repo, &["config", "merge.record=1.driver", &driver]);
    git(&repo, &["switch", "-q", "-c", "side"]);
    fs::write(repo.join("driven"), "1\nside\n3\n4\n5\n").unwrap();
    commit(&repo, "driven");
    let side = head(&repo);
    git(&repo, &["switch", "-q", "main"]);
    fs::write(repo.join("driven"), "1\n2\n3\n4\nmain\n").unwrap();
    commit(&repo, "driven");

    let merged = merged_tree(&repo, &head(&repo), &side).await.unwrap();

    assert!(merged.is_some(), "a text merge resolves driven");
    assert!(!ran.exists(), "the driver ran");
}
