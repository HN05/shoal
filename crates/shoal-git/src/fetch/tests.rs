use super::*;
use crate::{
    run_isolated,
    test_support::{git, git_with_identity, repository},
};
use std::fs;

#[tokio::test]
async fn cleans_up_fetch_resolution_and_operation_failures() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    // A tree can be fetched into a private ref, but cannot resolve to a commit.
    git(&repo, &["update-ref", "refs/test/tree", "HEAD^{tree}"]);
    for failure in ["fetch", "resolve", "operation"] {
        let mut reference = String::new();
        let error = with_temporary_ref::<()>(&repo, "test", run_isolated, async |fetched| {
            reference = fetched.to_owned();
            let source = match failure {
                "fetch" => "refs/heads/missing",
                "resolve" => "refs/test/tree",
                _ => "refs/heads/main",
            };
            fetch_commit(&repo, ".", source, fetched, run_isolated).await?;
            anyhow::bail!("operation failed")
        })
        .await
        .unwrap_err();
        let error = error.to_string();
        match failure {
            "fetch" => assert!(error.contains("couldn't find remote ref"), "{error}"),
            "resolve" => assert!(error.contains("names no commit"), "{error}"),
            _ => assert_eq!(error, "operation failed"),
        }
        assert!(!reference.is_empty());
        assert_eq!(git(&repo, &["for-each-ref", "refs/shoal/"]), "");
    }
}

#[tokio::test]
async fn cleanup_failure_preserves_operation_error_and_reports_success_failure() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    for operation_fails in [false, true] {
        let mut lock = None;
        let mut reference = String::new();
        let result = with_temporary_ref(&repo, "test", run_isolated, async |fetched| {
            fetch_commit(&repo, ".", "HEAD", fetched, run_isolated).await?;
            let lock_path = repo.join(".git").join(format!("{fetched}.lock"));
            fs::write(&lock_path, "locked").unwrap();
            lock = Some(lock_path);
            reference = fetched.to_owned();
            anyhow::ensure!(!operation_fails, "operation failed");
            Ok(())
        })
        .await;
        let error = result.unwrap_err().to_string();
        assert_eq!(
            error,
            if operation_fails {
                "operation failed"
            } else {
                "could not remove temporary fetch ref"
            }
        );
        fs::remove_file(lock.unwrap()).unwrap();
        git(&repo, &["update-ref", "-d", &reference]);
    }
}

#[tokio::test]
async fn remote_fetch_deletes_tracking_refs_of_deleted_branches() {
    let root = tempfile::tempdir().unwrap();
    let origin = repository(root.path(), "origin");
    git(&origin, &["branch", "gone"]);
    git(&origin, &["branch", "kept"]);
    let clone = root.path().join("clone");
    git(
        root.path(),
        &["clone", "--quiet", origin.to_str().unwrap(), "clone"],
    );
    git(&origin, &["branch", "-D", "gone"]);
    remote(&clone, "origin").await.unwrap();
    let refs = git(
        &clone,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/remotes/origin/",
        ],
    );
    assert!(refs.contains("refs/remotes/origin/kept"), "{refs}");
    assert!(!refs.contains("refs/remotes/origin/gone"), "{refs}");
}

#[tokio::test]
async fn overlapping_operations_keep_distinct_refs_until_consumed() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let barrier = tokio::sync::Barrier::new(2);
    let fetch_head = repo.join(".git/FETCH_HEAD");
    fs::write(&fetch_head, "sentinel\n").unwrap();
    let operation = async || {
        with_temporary_ref(&repo, "test", run_isolated, async |fetched| {
            let commit = fetch_commit(&repo, ".", "HEAD", fetched, run_isolated).await?;
            barrier.wait().await;
            let refs = git(
                &repo,
                &["for-each-ref", "--format=%(refname)", "refs/shoal/"],
            );
            assert_eq!(refs.lines().count(), 2);
            assert!(refs.lines().any(|reference| reference == fetched));
            assert_eq!(commit, git(&repo, &["rev-parse", "HEAD"]).trim());
            barrier.wait().await;
            Ok(fetched.to_owned())
        })
        .await
        .unwrap()
    };
    let (first, second) = tokio::join!(operation(), operation());
    assert_ne!(first, second);
    assert_eq!(git(&repo, &["for-each-ref", "refs/shoal/"]), "");
    assert_eq!(fs::read_to_string(fetch_head).unwrap(), "sentinel\n");
}

#[tokio::test]
async fn a_pushed_branch_is_fetched_and_a_missing_one_is_none() {
    let root = tempfile::tempdir().unwrap();
    let origin = repository(root.path(), "origin");
    let clone = root.path().join("clone");
    git(
        root.path(),
        &["clone", "--quiet", origin.to_str().unwrap(), "clone"],
    );
    git(&origin, &["checkout", "--quiet", "-b", "work"]);
    git(
        &origin,
        &["commit", "--quiet", "--allow-empty", "-m", "pushed"],
    );
    let tip = git(&origin, &["rev-parse", "HEAD"]).trim().to_owned();
    let work = BranchName::from("work");
    let fetched = pushed_branch(&clone, &work).await.unwrap();
    assert_eq!(fetched.as_ref().map(CommitId::as_str), Some(tip.as_str()));
    assert!(crate::has_commit(&clone, &tip).await.unwrap());
    let missing = pushed_branch(&clone, &BranchName::from("gone")).await;
    assert_eq!(missing.unwrap(), None);
}

#[tokio::test]
async fn a_pushed_branch_comes_from_the_push_url_where_it_differs_from_the_fetch_url() {
    let root = tempfile::tempdir().unwrap();
    let origin = repository(root.path(), "origin");
    let published = root.path().join("published.git");
    git(
        root.path(),
        &[
            "clone",
            "--quiet",
            "--bare",
            origin.to_str().unwrap(),
            "published.git",
        ],
    );
    git(
        root.path(),
        &["clone", "--quiet", origin.to_str().unwrap(), "clone"],
    );
    let clone = root.path().join("clone");
    git(
        &clone,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            published.to_str().unwrap(),
        ],
    );
    git(&clone, &["checkout", "--quiet", "-b", "work"]);
    git_with_identity(
        &clone,
        &["commit", "--quiet", "--allow-empty", "-m", "published"],
    );
    let tip = git(&clone, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&clone, &["push", "--quiet", "origin", "work"]);
    git(&clone, &["checkout", "--quiet", "--detach"]);
    git(&clone, &["branch", "--quiet", "-D", "work"]);
    git(&clone, &["reflog", "expire", "--expire=now", "--all"]);

    let fetched = pushed_branch(&clone, &BranchName::from("work"))
        .await
        .unwrap();

    assert_eq!(fetched.as_ref().map(CommitId::as_str), Some(tip.as_str()));
}

#[tokio::test]
async fn references_takes_the_refs_the_remote_has_and_leaves_out_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let remote = repository(root.path(), "remote");
    let repo = repository(root.path(), "repo");
    git(&remote, &["update-ref", "refs/shoal/queue/main", "HEAD"]);
    git(&remote, &["update-ref", "refs/heads/main-other", "HEAD"]);
    let head = CommitId::from(git(&remote, &["rev-parse", "HEAD"]).trim());
    let wanted = [
        "refs/heads/main",
        "refs/shoal/queue/main",
        "refs/heads/absent",
    ]
    .map(String::from);

    let fetched = references(&repo, remote.to_str().unwrap(), &wanted)
        .await
        .unwrap();

    let expected = BTreeMap::from([
        ("refs/heads/main".to_owned(), head.clone()),
        ("refs/shoal/queue/main".to_owned(), head),
    ]);
    assert_eq!(fetched, expected);
    assert_eq!(git(&repo, &["for-each-ref", "refs/shoal/"]), "");
}
