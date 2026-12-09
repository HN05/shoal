use super::*;
use crate::test_support::{commit, git, repository};

/// A repository with a fork of it, bare, whose `main` the repository's
/// HEAD is at, as a fork PR's workspace starts.
fn with_fork(root: &Path) -> (std::path::PathBuf, ForkHead) {
    let repo = repository(root, "repo");
    let fork = root.join("fork.git");
    git(root, &["clone", "--bare", "--quiet", "repo", "fork.git"]);
    git(&repo, &["switch", "--quiet", "--detach"]);
    let commit = git(&repo, &["rev-parse", "HEAD"]).trim().into();
    let head = ForkHead {
        remote: "pr-7".into(),
        url: fork.to_string_lossy().into_owned(),
        branch: "main".into(),
        commit,
    };
    (repo, head)
}

#[tokio::test]
async fn a_branch_that_tracks_a_fork_head_pushes_there_with_plain_git_push() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let branch = "pr-7".into();
    track_fork_head(&repo, &branch, &head).await?;
    crate::branch::create_at_head(&repo, &branch).await?;
    // A retry writes the same configuration again.
    track_fork_head(&repo, &branch, &head).await?;
    std::fs::write(repo.join("change"), "change\n")?;
    commit(&repo, "change");
    assert_eq!(
        tracking_ref(&repo, &branch, PullNumber::new(7)).await?,
        "refs/remotes/pr-7/main"
    );
    let status = git(&repo, &["status", "--short", "--branch"]);
    assert!(
        status.starts_with("## pr-7...pr-7/main [ahead 1]"),
        "{status}"
    );
    git(&repo, &["push", "--quiet"]);
    let local = git(&repo, &["rev-parse", "HEAD"]);
    let fork = root.path().join("fork.git");
    assert_eq!(git(&fork, &["rev-parse", "main"]), local);
    assert!(
        git(&fork, &["branch", "--list", "pr-7"]).is_empty(),
        "the push created a branch of the local name in the fork"
    );
    Ok(())
}

#[tokio::test]
async fn a_remote_of_the_name_that_fetches_elsewhere_is_refused() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    git(
        &repo,
        &["remote", "add", "pr-7", "https://example.com/other/repo"],
    );
    let error = track_fork_head(&repo, &"pr-7".into(), &head)
        .await
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("url https://example.com/other/repo"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn a_renamed_branch_still_pushes_to_the_fork_head() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let branch = "pr-7".into();
    track_fork_head(&repo, &branch, &head).await?;
    crate::branch::create_at_head(&repo, &branch).await?;
    crate::branch::rename(&repo, &branch, &"fix-7".into()).await?;
    let target = crate::push_target(&repo, &"fix-7".into()).await?;
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("pr-7", "main")
    );
    let refspecs = git(&repo, &["config", "--get-all", "remote.pr-7.push"]);
    assert_eq!(refspecs.trim(), "refs/heads/fix-7:refs/heads/main");
    Ok(())
}

#[tokio::test]
async fn a_head_is_recorded_only_in_the_fork_remotes_own_refs() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let branch = "pr-7".into();
    track_fork_head(&repo, &branch, &head).await?;
    crate::branch::create_at_head(&repo, &branch).await?;
    // A fetch refspec that stores the fork's head in a local branch.
    git(
        &repo,
        &[
            "config",
            "remote.pr-7.fetch",
            "+refs/heads/main:refs/heads/main",
        ],
    );
    let main = git(&repo, &["rev-parse", "refs/heads/main"]);
    std::fs::write(repo.join("change"), "change\n")?;
    commit(&repo, "change");
    let moved = git(&repo, &["rev-parse", "HEAD"]).trim().into();
    let error = record_head(&repo, &branch, PullNumber::new(7), &moved)
        .await
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("into no ref of its own"), "{message}");
    assert_eq!(git(&repo, &["rev-parse", "refs/heads/main"]), main);
    Ok(())
}

/// The push refspecs of a fork head's branch `pr-7` once a rename to
/// `fix-7` stopped after adding the new mapping, whichever way it ends.
async fn settled_after_a_stopped_rename(renamed: bool) -> Result<String> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let (from, to) = (BranchName::from("pr-7"), BranchName::from("fix-7"));
    track_fork_head(&repo, &from, &head).await?;
    crate::branch::create_at_head(&repo, &from).await?;
    let mapped = "refs/heads/fix-7:refs/heads/main";
    git(&repo, &["config", "--add", "remote.pr-7.push", mapped]);
    let (kept, dropped) = match renamed {
        true => {
            git(&repo, &["branch", "-m", "pr-7", "fix-7"]);
            (&to, &from)
        }
        false => (&from, &to),
    };
    crate::settle_push_refspecs(&repo, kept, dropped).await?;
    // Settling again changes nothing.
    crate::settle_push_refspecs(&repo, kept, dropped).await?;
    Ok(git(&repo, &["config", "--get-all", "remote.pr-7.push"]))
}

#[tokio::test]
async fn a_rename_stopped_before_git_ran_keeps_the_old_mapping_alone() -> Result<()> {
    let refspecs = settled_after_a_stopped_rename(false).await?;
    assert_eq!(refspecs.trim(), "refs/heads/pr-7:refs/heads/main");
    Ok(())
}

#[tokio::test]
async fn a_rename_stopped_after_git_ran_keeps_the_new_mapping_alone() -> Result<()> {
    let refspecs = settled_after_a_stopped_rename(true).await?;
    assert_eq!(refspecs.trim(), "refs/heads/fix-7:refs/heads/main");
    Ok(())
}

#[tokio::test]
async fn a_symbolic_tracking_ref_is_replaced_not_followed() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let branch = "pr-7".into();
    track_fork_head(&repo, &branch, &head).await?;
    crate::branch::create_at_head(&repo, &branch).await?;
    git(
        &repo,
        &["symbolic-ref", "refs/remotes/pr-7/main", "refs/heads/main"],
    );
    let main = git(&repo, &["rev-parse", "refs/heads/main"]);
    std::fs::write(repo.join("change"), "change\n")?;
    commit(&repo, "change");
    let moved: CommitId = git(&repo, &["rev-parse", "HEAD"]).trim().into();
    record_head(&repo, &branch, PullNumber::new(7), &moved).await?;
    assert_eq!(git(&repo, &["rev-parse", "refs/heads/main"]), main);
    let recorded = git(&repo, &["rev-parse", "refs/remotes/pr-7/main"]);
    assert_eq!(recorded.trim(), moved.as_str());
    Ok(())
}

#[tokio::test]
async fn a_head_is_recorded_only_for_a_branch_that_pushes_to_that_prs_fork() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let branch = "pr-7".into();
    track_fork_head(&repo, &branch, &head).await?;
    crate::branch::create_at_head(&repo, &branch).await?;
    let pull = PullNumber::new(7);
    git(
        &repo,
        &["remote", "add", "origin", "https://example.com/team/repo"],
    );
    git(
        &repo,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/origin/*",
        ],
    );
    // Another PR's fork is refused.
    let other = record_head(&repo, &branch, PullNumber::new(8), &head.commit).await;
    assert!(other.is_err(), "recorded for another PR");
    // An old name, once renamed, pushes to origin and records nothing.
    crate::branch::rename(&repo, &branch, &"fix-7".into()).await?;
    let error = record_head(&repo, &branch, pull, &head.commit)
        .await
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("not to PR #7's fork"), "{message}");
    let origin = git(&repo, &["for-each-ref", "refs/remotes/origin/"]);
    assert!(origin.is_empty(), "{origin}");
    record_head(&repo, &"fix-7".into(), pull, &head.commit).await?;
    Ok(())
}

#[tokio::test]
async fn a_retry_accepts_the_remote_it_wrote_under_a_url_rewrite() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let url = head.url.clone();
    git(
        &repo,
        &["config", "url.ssh://elsewhere/fork.git.insteadOf", &url],
    );
    let branch = "pr-7".into();
    track_fork_head(&repo, &branch, &head).await?;
    track_fork_head(&repo, &branch, &head).await?;
    Ok(())
}

#[tokio::test]
async fn a_cancelled_creation_leaves_the_name_free_of_the_forks_settings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    let branch = "pr-7".into();
    track_fork_head(&repo, &branch, &head).await?;
    forget_uncreated(&repo, &branch).await?;
    crate::branch::create_at_head(&repo, &branch).await?;
    let target = crate::push_target(&repo, &branch).await?;
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "pr-7")
    );
    // A created branch keeps its settings.
    assert!(forget_uncreated(&repo, &branch).await.is_err());
    Ok(())
}

#[tokio::test]
async fn a_remote_of_the_name_that_pushes_elsewhere_is_refused() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (repo, head) = with_fork(root.path());
    git(&repo, &["remote", "add", "pr-7", &head.url]);
    git(
        &repo,
        &[
            "remote",
            "set-url",
            "--push",
            "pr-7",
            "https://example.com/team/repo",
        ],
    );
    let error = track_fork_head(&repo, &"pr-7".into(), &head)
        .await
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("pushurl https://example.com/team/repo"),
        "{message}"
    );
    Ok(())
}
