use std::path::{Path, PathBuf};

use super::*;
use crate::git::config_value;
use crate::test_support::{git, reftable_repository, repository};

/// The ways a test repository keeps its refs: in files, which gix reads,
/// and in a reftable, which Git reads for it.
type Create = fn(&Path, &str) -> PathBuf;

/// Push-remote reads in a repository `create` makes.
async fn push_remote_reads(create: Create) {
    let root = tempfile::tempdir().unwrap();
    let repo = create(root.path(), "repo");
    assert_eq!(push_remote(&repo, &"topic".into()).await.unwrap(), "origin");
    git(&repo, &["config", "remote.pushDefault", "fork"]);
    assert_eq!(push_remote(&repo, &"topic".into()).await.unwrap(), "fork");
    git(&repo, &["config", "branch.topic.pushRemote", "mine"]);
    assert_eq!(push_remote(&repo, &"topic".into()).await.unwrap(), "mine");
    assert_eq!(push_remote(&repo, &"other".into()).await.unwrap(), "fork");
    git(&repo, &["config", "branch.dotted.name.pushRemote", "dots"]);
    let dotted = config_value(&repo, "branch.dotted.name.pushRemote").await;
    assert_eq!(dotted.unwrap().as_deref(), Some("dots"));
}

#[tokio::test]
async fn push_remotes_read_in_a_repository_with_its_refs_in_files() {
    push_remote_reads(repository).await;
}

#[tokio::test]
async fn push_remotes_read_in_a_reftable_repository() {
    push_remote_reads(reftable_repository).await;
}

/// Push targets of branches in a repository `create` makes.
async fn push_target_reads(create: Create) {
    let root = tempfile::tempdir().unwrap();
    let repo = create(root.path(), "repo");
    let target = |remote: &str, branch: &str| PushTarget {
        remote: remote.into(),
        branch: branch.into(),
    };
    let at = repo.as_path();
    let read =
        move |name: &'static str| async move { push_target(at, &name.into()).await.unwrap() };
    assert_eq!(read("topic").await, target("origin", "topic"));
    git(&repo, &["config", "branch.pr-7.pushRemote", "pr-7"]);
    let push = "remote.pr-7.push";
    git(
        &repo,
        &["config", "--add", push, "refs/heads/other:refs/heads/x"],
    );
    git(
        &repo,
        &["config", "--add", push, "refs/heads/pr-7:refs/heads/main"],
    );
    assert_eq!(read("pr-7").await, target("pr-7", "main"));
    // HEAD stands for the branch checked out where the push runs.
    git(&repo, &["switch", "-q", "-c", "topic"]);
    git(
        &repo,
        &[
            "config",
            "remote.origin.push",
            "HEAD:refs/heads/review-head",
        ],
    );
    assert_eq!(read("topic").await, target("origin", "review-head"));
    assert_eq!(read("other").await, target("origin", "other"));
    // A short name stands for a branch, as Git reads it.
    git(
        &repo,
        &["config", "remote.origin.push", "topic:review-topic"],
    );
    assert_eq!(read("topic").await, target("origin", "review-topic"));
    // A glob maps what its `*` matched; a ref outside `refs/heads/` keeps
    // the branch's own name.
    git(
        &repo,
        &[
            "config",
            "remote.origin.push",
            "refs/heads/*:refs/heads/mine/*",
        ],
    );
    assert_eq!(read("topic").await, target("origin", "mine/topic"));
    git(
        &repo,
        &["config", "remote.origin.push", "refs/heads/*:refs/for/*"],
    );
    assert_eq!(read("topic").await, target("origin", "topic"));
}

#[tokio::test]
async fn push_targets_read_in_a_repository_with_its_refs_in_files() {
    push_target_reads(repository).await;
}

#[tokio::test]
async fn push_targets_read_in_a_reftable_repository() {
    push_target_reads(reftable_repository).await;
}
