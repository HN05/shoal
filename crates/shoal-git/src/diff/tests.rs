use shoal_protocol::diffs::DiffDisplay;

use super::shown_elsewhere;
use crate::test_support::{git, git_with_identity, repository};

async fn shown(repo: &std::path::Path, patch: bool) -> String {
    let display = DiffDisplay {
        patch,
        ..DiffDisplay::default()
    };
    let output = shown_elsewhere(repo, "HEAD", display)
        .output()
        .await
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[tokio::test]
async fn a_patch_leaves_out_the_repositorys_external_diff_tool_and_prefixes() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    std::fs::write(repo.join("tracked"), "changed\n").unwrap();
    git(&repo, &["config", "diff.external", "echo external tool"]);
    git(&repo, &["config", "diff.mnemonicPrefix", "true"]);
    let shown_by_tool = shown(&repo, false).await;
    assert!(
        shown_by_tool.starts_with("external tool"),
        "{shown_by_tool}"
    );
    let patch = shown(&repo, true).await;
    assert!(
        patch.starts_with("diff --git a/tracked b/tracked"),
        "{patch}"
    );
    assert!(patch.contains("\n+++ b/tracked\n"), "{patch}");
}

#[tokio::test]
async fn directories_diff_by_their_files() {
    let root = tempfile::tempdir().unwrap();
    for (directory, contents) in [("old", "one\n"), ("new", "two\n")] {
        std::fs::create_dir(root.path().join(directory)).unwrap();
        std::fs::write(root.path().join(directory).join("SKILL.md"), contents).unwrap();
    }
    let diff = super::between_directories(root.path(), "old", "new")
        .await
        .unwrap();
    assert!(diff.contains("-one\n+two\n"), "{diff}");
    let same = super::between_directories(root.path(), "old", "old")
        .await
        .unwrap();
    assert_eq!(same, "");
}

fn commit_empty(repo: &std::path::Path, subject: &str) -> String {
    git_with_identity(repo, &["commit", "--allow-empty", "-m", subject]);
    git(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

fn fork_point(repo: &std::path::Path) -> String {
    git(repo, &["merge-base", "--fork-point", "main", "HEAD"])
        .trim()
        .to_owned()
}

#[tokio::test]
async fn a_branch_starts_at_the_merge_base_when_the_reflog_is_stale() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let logged = commit_empty(&repo, "logged");
    let unlogged = commit_empty(&repo, "unlogged");
    git(&repo, &["reflog", "delete", "main@{0}"]);
    git(&repo, &["switch", "-c", "topic"]);
    commit_empty(&repo, "topic");
    assert_eq!(fork_point(&repo), logged);
    let start = super::branch_start(&repo, "main").await.unwrap();
    assert_eq!(start.as_str(), unlogged);
}

#[tokio::test]
async fn a_branch_starts_at_the_fork_point_after_its_base_is_rewritten() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let kept = commit_empty(&repo, "kept");
    let forked = commit_empty(&repo, "forked");
    git(&repo, &["switch", "-c", "topic"]);
    commit_empty(&repo, "topic");
    git(&repo, &["switch", "main"]);
    git(&repo, &["reset", "--hard", &kept]);
    commit_empty(&repo, "rewritten");
    git(&repo, &["switch", "topic"]);
    let start = super::branch_start(&repo, "main").await.unwrap();
    assert_eq!(start.as_str(), forked);
}

#[tokio::test]
async fn work_starts_past_a_merged_base_only_while_head_holds_it() {
    let root = tempfile::tempdir().unwrap();
    let repo = repository(root.path(), "repo");
    let start = commit_empty(&repo, "start");
    git(&repo, &["switch", "-c", "upper"]);
    let merged = commit_empty(&repo, "base work");
    commit_empty(&repo, "upper work");
    let merged_head = merged.as_str().into();
    let past = |start: &str| super::past_merged(&repo, start.into(), &merged_head);
    assert_eq!(past(&start).await.unwrap().as_str(), merged);
    // A start past the merged head stays.
    let newer = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    assert_eq!(past(&newer).await.unwrap().as_str(), newer);
    // Once HEAD rebases past the merge, the start is the branch's again.
    git(&repo, &["switch", "-C", "upper", "main"]);
    commit_empty(&repo, "upper work again");
    assert_eq!(past(&start).await.unwrap().as_str(), start);
}
