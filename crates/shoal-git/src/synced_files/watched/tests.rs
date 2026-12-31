use std::fs;

use super::*;
use crate::left_out::tag_as_cache;
use crate::test_support::repository_with;

#[tokio::test]
async fn only_paths_a_copy_syncs_remain() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(
        root.path(),
        "repo",
        &[(".gitignore", "*.log\nbuild/\n"), ("tracked.log", "kept\n")],
    );
    tag_as_cache(&repo.join("target"));
    fs::create_dir_all(repo.join("target/debug")).unwrap();
    let paths = [
        "src/main.rs",
        "notes.log",
        "tracked.log",
        "build/out.o",
        "target",
        "target/debug/app",
        "gone.txt",
    ];

    let syncable = syncable(&repo, paths.map(str::to_owned).to_vec())
        .await
        .unwrap();

    assert_eq!(syncable, ["src/main.rs", "tracked.log", "gone.txt"]);
}

#[tokio::test]
async fn nothing_ignored_leaves_every_path() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[("a", "1\n")]);

    let syncable = syncable(&repo, vec!["a".to_owned(), "b/c".to_owned()])
        .await
        .unwrap();

    assert_eq!(syncable, ["a", "b/c"]);
}
