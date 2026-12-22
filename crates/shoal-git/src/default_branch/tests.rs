use super::*;
use crate::test_support::{commit, git, repository};
use std::fs;

#[tokio::test]
async fn the_fetched_default_branch_waits_for_a_recorded_remote_head() {
    let root = tempfile::tempdir().unwrap();
    let origin = repository(root.path(), "origin");
    fs::write(origin.join("README"), "readme").unwrap();
    commit(&origin, "README");
    let origin_branch = git(&origin, &["branch", "--show-current"]);
    let checkout = root.path().join("checkout");
    git(
        root.path(),
        &["clone", "--quiet", origin.to_str().unwrap(), "checkout"],
    );

    git(&checkout, &["remote", "set-head", "origin", "--delete"]);
    assert_eq!(fetched(&checkout).await.unwrap(), None);

    git(&checkout, &["remote", "set-head", "origin", "--auto"]);
    let recorded = fetched(&checkout).await.unwrap().unwrap();
    assert_eq!(recorded.remote.as_deref(), Some("origin"));
    assert_eq!(recorded.name.as_str(), origin_branch.trim());

    assert_eq!(
        fetched(&origin).await.unwrap().unwrap().remote,
        None,
        "a repository without remotes has its own default branch"
    );
}
