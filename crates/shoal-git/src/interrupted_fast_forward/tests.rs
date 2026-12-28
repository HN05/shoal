use std::{fs, path::PathBuf};

use shoal_refs::CommitId;

use crate::test_support::{commit, git, repository};

/// A checkout whose fast-forward of `main` from `start` to `target` failed at
/// the branch write, with `upstream` one commit further.
struct Interrupted {
    _root: tempfile::TempDir,
    repo: PathBuf,
    start: String,
    target: String,
    upstream: CommitId,
}

impl Interrupted {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let repo = repository(root.path(), "repo");
        fs::write(repo.join("changed"), "old\n").unwrap();
        commit(&repo, "changed");
        let head = || git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
        let start = head();
        git(&repo, &["switch", "-q", "-c", "upstream"]);
        fs::write(repo.join("changed"), "new\n").unwrap();
        fs::write(repo.join("added"), "added\n").unwrap();
        commit(&repo, "changed");
        commit(&repo, "added");
        let target = head();
        fs::write(repo.join("later"), "later\n").unwrap();
        commit(&repo, "later");
        let upstream = head().as_str().into();
        git(&repo, &["switch", "-q", "main"]);

        let lock = repo.join(".git/refs/heads/main.lock");
        fs::write(&lock, "").unwrap();
        crate::branch::fast_forward(&repo, &target)
            .await
            .unwrap_err();
        fs::remove_file(lock).unwrap();
        let interrupted = Self {
            _root: root,
            repo,
            start,
            target,
            upstream,
        };
        assert_eq!(interrupted.main(), interrupted.start);
        assert!(!interrupted.status().is_empty());
        interrupted
    }

    fn main(&self) -> String {
        git(&self.repo, &["rev-parse", "main"]).trim().to_owned()
    }

    fn status(&self) -> String {
        git(&self.repo, &["status", "--porcelain"])
    }

    async fn finish(&self) -> Option<CommitId> {
        super::finish(&self.repo, &"main".into(), &self.upstream)
            .await
            .unwrap()
    }

    async fn assert_untouched(&self) {
        let status = self.status();
        assert_eq!(self.finish().await, None);
        assert_eq!(self.main(), self.start);
        assert_eq!(self.status(), status);
    }
}

#[tokio::test]
async fn the_branch_moves_to_the_commit_its_checkout_holds() {
    let f = Interrupted::new().await;
    assert_eq!(f.finish().await, Some(f.target.as_str().into()));
    assert_eq!(f.main(), f.target);
    assert_eq!(f.status(), "");
}

#[tokio::test]
async fn a_staged_change_of_its_own_keeps_the_branch() {
    let f = Interrupted::new().await;
    fs::write(f.repo.join("changed"), "mine\n").unwrap();
    git(&f.repo, &["add", "changed"]);
    f.assert_untouched().await;
}

#[tokio::test]
async fn an_unstaged_change_keeps_the_branch() {
    let f = Interrupted::new().await;
    fs::write(f.repo.join("changed"), "mine\n").unwrap();
    f.assert_untouched().await;
}

#[tokio::test]
async fn an_untracked_file_keeps_the_branch() {
    let f = Interrupted::new().await;
    fs::write(f.repo.join("mine"), "mine\n").unwrap();
    f.assert_untouched().await;
}

#[tokio::test]
async fn an_unfinished_merge_keeps_the_branch() {
    let f = Interrupted::new().await;
    fs::write(f.repo.join(".git/MERGE_HEAD"), format!("{}\n", f.target)).unwrap();
    f.assert_untouched().await;
}

#[tokio::test]
async fn a_commit_the_upstream_lacks_keeps_the_branch() {
    let mut f = Interrupted::new().await;
    f.upstream = f.start.as_str().into();
    f.assert_untouched().await;
}

#[tokio::test]
async fn a_soft_reset_keeps_the_branch() {
    let f = Interrupted::new().await;
    git(&f.repo, &["reset", "-q", "--hard", &f.target]);
    git(&f.repo, &["reset", "-q", "--soft", &f.start]);
    assert_ne!(f.status(), "");
    f.assert_untouched().await;
}

#[tokio::test]
async fn staged_upstream_content_without_a_merge_keeps_the_branch() {
    let f = Interrupted::new().await;
    git(&f.repo, &["update-ref", "-d", "ORIG_HEAD"]);
    f.assert_untouched().await;
}
