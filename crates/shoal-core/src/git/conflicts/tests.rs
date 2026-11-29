use std::fs;

use crate::test_support::{commit, git, repository};

#[tokio::test]
async fn a_conflicted_merge_lists_its_conflicted_paths() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    fs::write(repo.join("untouched"), "untouched\n").unwrap();
    commit(&repo, "untouched");
    git(&repo, &["switch", "-q", "-c", "other"]);
    fs::write(repo.join("tracked"), "other\n").unwrap();
    commit(&repo, "tracked");
    git(&repo, &["switch", "-q", "main"]);
    fs::write(repo.join("tracked"), "main\n").unwrap();
    commit(&repo, "tracked");
    let paths = super::merge_conflicts(&repo, "main", "other")
        .await
        .unwrap();
    assert_eq!(paths, ["tracked"]);
}

#[tokio::test]
async fn the_paths_two_commits_differ_in_are_listed_with_those_deleted() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let start = git(&repo, &["rev-parse", "HEAD"]);
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join("src/work"), "work\n").unwrap();
    commit(&repo, "src/work");
    git(&repo, &["rm", "-q", "tracked"]);
    commit(&repo, "tracked");
    let changed = super::changed_between(&repo, start.trim(), "HEAD")
        .await
        .unwrap();
    assert_eq!(changed.paths, ["src/work", "tracked"]);
    assert_eq!(changed.deleted, ["tracked"]);
}
