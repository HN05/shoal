use std::fs;

use crate::test_support::{commit, git, git_with_identity, repository};

#[tokio::test]
async fn unfinished_operation_reads_the_checkouts_own_git_dir() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let linked = root.path().join("linked");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            linked.to_str().unwrap(),
        ],
    );
    assert_eq!(super::unfinished_operation(&repo).await.unwrap(), None);

    let linked_git_dir = repo.join(".git/worktrees/linked");
    fs::create_dir(linked_git_dir.join("rebase-merge")).unwrap();
    assert_eq!(
        super::unfinished_operation(&linked).await.unwrap(),
        Some("rebase-merge")
    );
    assert_eq!(super::unfinished_operation(&repo).await.unwrap(), None);

    fs::write(repo.join(".git/MERGE_HEAD"), "").unwrap();
    assert_eq!(
        super::unfinished_operation(&repo).await.unwrap(),
        Some("MERGE_HEAD")
    );
}

/// A repository whose `main` was pushed to `origin`, a bare clone, with
/// the push of its next commit the test makes.
struct Published {
    _root: tempfile::TempDir,
    repo: std::path::PathBuf,
    origin: std::path::PathBuf,
    push: crate::model::MergePush,
}

impl Published {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let repo = repository(root.path(), "repo");
        let origin = root.path().join("origin.git");
        git(
            &repo,
            &["clone", "-q", "--bare", ".", origin.to_str().unwrap()],
        );
        git(
            &repo,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        git(&repo, &["fetch", "-q", "origin"]);
        let push = crate::model::MergePush {
            remote: "origin".to_owned(),
            reference: "refs/heads/main".to_owned(),
        };
        Self {
            _root: root,
            repo,
            origin,
            push,
        }
    }

    fn commit(&self, file: &str) -> shoal_refs::CommitId {
        fs::write(self.repo.join(file), "work\n").unwrap();
        commit(&self.repo, file);
        git(&self.repo, &["rev-parse", "HEAD"]).trim().into()
    }
}

#[tokio::test]
async fn a_pushed_merge_is_published_and_an_unpushed_one_is_not() {
    let published = Published::new();
    let commit = published.commit("feature");
    let unpushed = super::published(&published.repo, &published.push, &commit).await;
    assert!(!unpushed.unwrap());

    super::push_merge(&published.repo, &published.push, &commit)
        .await
        .unwrap();

    let pushed = super::published(&published.repo, &published.push, &commit).await;
    assert!(pushed.unwrap());
}

#[tokio::test]
async fn a_merge_the_remote_branch_moved_past_is_published() {
    let published = Published::new();
    let commit = published.commit("feature");
    super::push_merge(&published.repo, &published.push, &commit)
        .await
        .unwrap();
    let tree = format!("{commit}^{{tree}}");
    let args = ["commit-tree", &tree, "-p", commit.as_str(), "-m", "later"];
    let later = git_with_identity(&published.origin, &args)
        .trim()
        .to_owned();
    git(
        &published.origin,
        &["update-ref", "refs/heads/main", &later],
    );
    let absent = crate::has_commit(&published.repo, &later).await;
    assert!(!absent.unwrap(), "the later commit is already here");

    let moved = super::published(&published.repo, &published.push, &commit).await;

    assert!(moved.unwrap());
    let tracking = git(&published.repo, &["rev-parse", "origin/main"]);
    assert_eq!(tracking.trim(), later);
}
