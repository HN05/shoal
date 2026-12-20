use super::*;
use crate::test_support::{git, repository};

#[tokio::test]
async fn names_the_commit_the_ref_has_where_the_remote_pushes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "work");
    let remote = root.path().join("remote.git");
    let bare = remote.to_str().unwrap();
    git(root.path(), &["init", "--quiet", "--bare", bare]);
    git(
        &repo,
        &["remote", "add", "origin", "https://forge.example/repo.git"],
    );
    git(&repo, &["remote", "set-url", "--push", "origin", bare]);
    git(
        &repo,
        &["push", "--quiet", "origin", "HEAD:refs/heads/topic"],
    );
    let head = CommitId::from(git(&repo, &["rev-parse", "HEAD"]).trim());

    let pushed = pushed_commit(&repo, "origin", None, "refs/heads/topic").await;
    let absent = pushed_commit(&repo, "origin", Some(bare), "refs/heads/main").await;

    assert_eq!(pushed.unwrap(), Some(head));
    assert_eq!(absent.unwrap(), None);
}
