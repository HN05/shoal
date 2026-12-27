use std::{
    fs,
    path::{Path, PathBuf},
};

use super::fingerprint;
use crate::test_support::{git, reftable_repository, repository};

async fn follows_the_settings(create: fn(&Path, &str) -> PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let repo = create(root.path(), "repo");
    let read = async || fingerprint(&repo).await.unwrap();
    let plain = read().await;
    assert_eq!(read().await, plain);

    git(&repo, &["config", "branch.topic.merge", "refs/heads/main"]);
    git(&repo, &["config", "remote.fork.url", "../fork"]);
    assert_eq!(read().await, plain, "a workspace's own config");

    fs::create_dir_all(repo.join(".git/info")).unwrap();
    fs::write(repo.join(".git/info/attributes"), "* merge=union\n").unwrap();
    let with_info = read().await;
    assert_ne!(with_info, plain);

    git(&repo, &["config", "merge.renames", "false"]);
    let with_config = read().await;
    assert_ne!(with_config, with_info);

    let attributes = root.path().join("attributes");
    fs::write(&attributes, "").unwrap();
    let path = attributes.to_str().unwrap();
    git(&repo, &["config", "core.attributesFile", path]);
    let with_file = read().await;
    fs::write(&attributes, "* -merge\n").unwrap();
    assert_ne!(read().await, with_file, "the contents of the user's file");
}

#[tokio::test]
async fn the_fingerprint_follows_the_settings() {
    follows_the_settings(repository).await;
}

#[tokio::test]
async fn the_fingerprint_follows_the_settings_git_reads() {
    follows_the_settings(reftable_repository).await;
}
