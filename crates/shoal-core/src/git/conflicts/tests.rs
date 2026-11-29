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
async fn a_branch_lists_the_paths_it_changed_since_its_fork_point() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    git(&repo, &["switch", "-q", "-c", "work"]);
    fs::create_dir(repo.join("src")).unwrap();
    fs::write(repo.join("src/work"), "work\n").unwrap();
    commit(&repo, "src/work");
    git(&repo, &["switch", "-q", "main"]);
    fs::write(repo.join("later"), "on main after the fork\n").unwrap();
    commit(&repo, "later");
    let paths = super::changed_since_fork(&repo, "work", "main")
        .await
        .unwrap();
    assert_eq!(paths, ["src/work"]);
}
