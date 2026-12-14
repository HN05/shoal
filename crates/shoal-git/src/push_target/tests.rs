use std::path::{Path, PathBuf};

use super::*;
use crate::config_value;
use crate::test_support::{git, reftable_repository, repository};

type Create = fn(&Path, &str) -> PathBuf;

async fn push_remote_reads(create: Create) {
    let root = tempfile::tempdir().unwrap();
    let repo = create(root.path(), "repo");
    assert_eq!(push_remote(&repo, &"topic".into()).await.unwrap(), "origin");
    let branch = BranchName::from("topic");
    let destinations = || workspace_push_remotes(&repo, &branch);
    git(
        &repo,
        &["remote", "add", "publish", "https://example.org/pub"],
    );
    assert_eq!(destinations().await.unwrap(), ["origin", "publish"]);
    git(
        &repo,
        &["remote", "add", "other", "https://example.org/other"],
    );
    assert_eq!(destinations().await.unwrap(), ["origin"]);
    git(&repo, &["config", "branch.topic.remote", "other"]);
    assert_eq!(destinations().await.unwrap(), ["origin", "other"]);
    git(&repo, &["config", "remote.pushDefault", "fork"]);
    assert_eq!(destinations().await.unwrap(), ["fork"]);
    assert_eq!(push_remote(&repo, &"topic".into()).await.unwrap(), "fork");
    git(&repo, &["config", "branch.topic.pushRemote", "mine"]);
    assert_eq!(destinations().await.unwrap(), ["mine"]);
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
    git(
        &repo,
        &["config", "remote.origin.push", "topic:review-topic"],
    );
    assert_eq!(read("topic").await, target("origin", "review-topic"));
    git(
        &repo,
        &["config", "--add", "remote.origin.push", "HEAD:mirror"],
    );
    assert_eq!(read("topic").await, target("origin", "review-topic"));
    let mapped = mapped_push_branches(&repo, "origin", &"topic".into())
        .await
        .unwrap();
    assert_eq!(
        mapped,
        [BranchName::from("review-topic"), BranchName::from("mirror")]
    );
    for spec in ["+:", "HEAD"] {
        git(&repo, &["config", "--add", "remote.origin.push", spec]);
        let published = workspace_push_branches(&repo, "origin", &"topic".into())
            .await
            .unwrap();
        assert_eq!(
            published,
            [
                BranchName::from("review-topic"),
                BranchName::from("mirror"),
                BranchName::from("topic")
            ]
        );
        git(
            &repo,
            &[
                "config",
                "--fixed-value",
                "--unset",
                "remote.origin.push",
                spec,
            ],
        );
    }
    git(
        &repo,
        &[
            "config",
            "--replace-all",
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
async fn implicit_upstream_pushes_require_the_tracking_remote_and_no_push_refspec() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let topic = BranchName::from("topic");
    let upstream = |remote: &'static str| implicit_push_upstream(&repo, remote, &topic);
    git(&repo, &["config", "branch.topic.remote", "publish"]);
    git(
        &repo,
        &["config", "branch.topic.merge", "refs/heads/review"],
    );
    git(&repo, &["config", "push.default", "current"]);
    assert_eq!(upstream("publish").await.unwrap(), None);
    git(&repo, &["config", "push.default", "upstream"]);
    assert_eq!(upstream("origin").await.unwrap(), None);
    assert_eq!(upstream("publish").await.unwrap(), Some("review".into()));
    git(&repo, &["config", "remote.publish.push", "other:other"]);
    assert_eq!(upstream("publish").await.unwrap(), None);
}

#[tokio::test]
async fn push_targets_read_in_a_repository_with_its_refs_in_files() {
    push_target_reads(repository).await;
}

#[tokio::test]
async fn push_targets_read_in_a_reftable_repository() {
    push_target_reads(reftable_repository).await;
}
