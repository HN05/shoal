use std::fs;
use std::path::Path;

use shoal_refs::CommitId;

use super::{commits, patch_ids};
use crate::test_support::{commit, git, git_with_identity, repository};

fn rev(repo: &Path, revision: &str) -> CommitId {
    git(repo, &["rev-parse", revision]).trim().into()
}

fn change(repo: &Path, file: &str, text: &str) {
    fs::write(repo.join(file), text).unwrap();
    commit(repo, file);
}

#[tokio::test]
async fn a_rebased_series_keeps_its_patch_ids_and_an_edited_one_does_not() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let base = rev(&repo, "HEAD");
    git(&repo, &["switch", "-q", "-c", "work"]);
    change(&repo, "one", "one\n");
    change(&repo, "two", "two\n");
    let reviewed = rev(&repo, "HEAD");
    let series = patch_ids(&repo, &base, &reviewed).await.unwrap().unwrap();
    assert_eq!(series.len(), 2, "{series:?}");

    git(&repo, &["switch", "-q", "-c", "main-moved", base.as_ref()]);
    change(&repo, "elsewhere", "elsewhere\n");
    let moved = rev(&repo, "HEAD");
    git(&repo, &["switch", "-q", "work"]);
    git_with_identity(&repo, &["rebase", "-q", "main-moved"]);
    let rebased = patch_ids(&repo, &moved, &rev(&repo, "HEAD")).await.unwrap();
    assert_eq!(rebased, Some(series.clone()));

    change(&repo, "two", "two, edited\n");
    let edited = patch_ids(&repo, &moved, &rev(&repo, "HEAD")).await.unwrap();
    assert_ne!(edited, Some(series));
}

#[tokio::test]
async fn a_series_with_a_merge_has_no_patch_ids() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let base = rev(&repo, "HEAD");
    git(&repo, &["switch", "-q", "-c", "side"]);
    change(&repo, "side", "side\n");
    git(&repo, &["switch", "-q", "-c", "work", base.as_ref()]);
    change(&repo, "one", "one\n");
    git_with_identity(&repo, &["merge", "-q", "--no-edit", "side"]);
    let merged = patch_ids(&repo, &base, &rev(&repo, "HEAD")).await.unwrap();
    assert_eq!(merged, None);
}

#[tokio::test]
async fn a_whitespace_or_binary_change_changes_a_series_patch_ids() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let base = rev(&repo, "HEAD");
    git(&repo, &["switch", "-q", "-c", "work"]);
    change(&repo, "script.py", "if True:\n    pass\n");
    fs::write(repo.join("image.bin"), [0_u8, 1, 2]).unwrap();
    commit(&repo, "image.bin");
    let reviewed = patch_ids(&repo, &base, &rev(&repo, "HEAD")).await.unwrap();

    git(&repo, &["switch", "-q", "-c", "indented", base.as_ref()]);
    change(&repo, "script.py", "if True:\n  pass\n");
    fs::write(repo.join("image.bin"), [0_u8, 1, 2]).unwrap();
    commit(&repo, "image.bin");
    let indented = patch_ids(&repo, &base, &rev(&repo, "HEAD")).await.unwrap();
    assert_ne!(indented, reviewed);

    git(&repo, &["switch", "-q", "-c", "binary", base.as_ref()]);
    change(&repo, "script.py", "if True:\n    pass\n");
    fs::write(repo.join("image.bin"), [0_u8, 1, 3]).unwrap();
    commit(&repo, "image.bin");
    let binary = patch_ids(&repo, &base, &rev(&repo, "HEAD")).await.unwrap();
    assert_ne!(binary, reviewed);
}

#[tokio::test]
async fn a_series_lists_each_commit_with_its_parent_subject_and_patch_id() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let base = rev(&repo, "HEAD");
    git(&repo, &["switch", "-q", "-c", "work"]);
    change(&repo, "one", "one\n");
    let first = rev(&repo, "HEAD");
    git_with_identity(
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "Change nothing"],
    );
    change(&repo, "two", "two\n");
    let head = rev(&repo, "HEAD");
    let commits = commits(&repo, &base, &head).await.unwrap().unwrap();
    let parents: Vec<&CommitId> = commits.iter().map(|commit| &commit.parent).collect();
    assert_eq!(parents[0], &base);
    assert_eq!(parents[1], &first);
    assert_eq!(commits[1].subject, "Change nothing");
    assert_eq!(commits[1].patch_id, "", "{commits:?}");
    assert_eq!(commits[2].commit, head);
    let ids = patch_ids(&repo, &base, &head).await.unwrap().unwrap();
    let listed: Vec<&str> = commits
        .iter()
        .map(|commit| commit.patch_id.as_str())
        .collect();
    assert_eq!(ids, listed);
    assert!(ids[0] != ids[2] && !ids[2].is_empty(), "{ids:?}");
}
