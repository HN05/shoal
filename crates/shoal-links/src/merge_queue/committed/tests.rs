use std::fs;

use shoal_core::test_support::{commit, git, repository_with};
use shoal_forge_types::items::action::MergeMethod;

use shoal_refs::CommitId;

use super::{committed_settings, fetched_settings, sensitive_at};

const QUEUE: &str = "[merge]\nmethod = 'squash'\n[merge.queue]\nenabled = true\nchecks = ['ci / test']\n\
     [conflicts]\nsensitive = ['version']\n";

#[tokio::test]
async fn the_remote_default_branch_decides_the_queue_settings() {
    let root = tempfile::tempdir().unwrap();
    let origin = repository_with(root.path(), "origin", &[(".shoal.toml", QUEUE)]);
    let checkout = root.path().join("checkout");
    let clone = [
        "clone",
        "--quiet",
        origin.to_str().unwrap(),
        checkout.to_str().unwrap(),
    ];
    git(root.path(), &clone);
    fs::write(checkout.join(".shoal.toml"), "").unwrap();
    commit(&checkout, ".shoal.toml");

    let settings = committed_settings(&checkout).await.unwrap().unwrap();
    assert_eq!(settings.label, "merge");
    let origin_branch = git(&origin, &["branch", "--show-current"]);
    assert_eq!(settings.default_branch.as_str(), origin_branch.trim());
    assert_eq!(settings.settings.method, MergeMethod::Squash);

    fs::write(origin.join(".shoal.toml"), "").unwrap();
    commit(&origin, ".shoal.toml");
    git(&checkout, &["fetch", "--quiet", "origin"]);
    assert_eq!(committed_settings(&checkout).await.unwrap(), None);
}

#[tokio::test]
async fn an_unrecorded_default_branch_is_looked_up_for_a_merge_alone() {
    let root = tempfile::tempdir().unwrap();
    let origin = repository_with(root.path(), "origin", &[(".shoal.toml", QUEUE)]);
    let checkout = root.path().join("checkout");
    let clone = [
        "clone",
        "--quiet",
        origin.to_str().unwrap(),
        checkout.to_str().unwrap(),
    ];
    git(root.path(), &clone);
    git(&checkout, &["remote", "set-head", "origin", "--delete"]);

    assert_eq!(fetched_settings(&checkout).await.unwrap(), None);
    assert!(committed_settings(&checkout).await.unwrap().is_some());
    assert!(fetched_settings(&checkout).await.unwrap().is_some());

    git(&checkout, &["remote", "set-head", "origin", "--delete"]);
    let gone = root.path().join("gone");
    git(
        &checkout,
        &["remote", "set-url", "origin", gone.to_str().unwrap()],
    );
    let unknown = committed_settings(&checkout).await.unwrap_err();
    assert!(
        format!("{unknown:#}").contains("merge queue"),
        "{unknown:#}"
    );
}

#[tokio::test]
async fn a_commit_keeps_the_sensitive_files_its_config_lists() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository_with(root.path(), "repo", &[(".shoal.toml", QUEUE)]);
    let head = |repo| CommitId::from(git(repo, &["rev-parse", "HEAD"]).trim().to_owned());
    let listed = head(&repo);
    fs::write(repo.join(".shoal.toml"), "").unwrap();
    commit(&repo, ".shoal.toml");

    assert_eq!(sensitive_at(&repo, &listed).await.unwrap(), ["version"]);
    let unlisted = sensitive_at(&repo, &head(&repo)).await.unwrap();
    assert!(unlisted.is_empty(), "{unlisted:?}");
}
