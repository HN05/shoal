use super::*;
use crate::model::{Head, LinkedItem};
use shoal_core::git::fork_head::{ForkHead, track_fork_head};
use shoal_core::test_support::{commit, git, repository};
use shoal_protocol::state::WorkspaceState;

/// A commit made on top of the worktree's HEAD.
fn committed(repo: &std::path::Path, file: &str) -> String {
    std::fs::write(repo.join(file), format!("{file}\n")).unwrap();
    commit(repo, file);
    git(repo, &["rev-parse", "HEAD"]).trim().to_owned()
}

#[tokio::test]
async fn a_branch_that_pushes_to_a_fork_head_reviews_the_forks_head() -> Result<()> {
    let root = tempfile::tempdir()?;
    let repo = repository(root.path(), "repo");
    let on_origin = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/main", &on_origin],
    );
    git(&repo, &["switch", "-q", "--detach"]);
    let on_fork = committed(&repo, "fork");
    let branch = "pr-9".into();
    let head = ForkHead {
        remote: "pr-9".into(),
        url: "https://forge.example/someone/repo.git".into(),
        branch: "main".into(),
        commit: on_fork.clone().into(),
    };
    track_fork_head(&repo, &branch, &head).await?;
    git::branch::create_at_head(&repo, &branch).await?;
    let local = committed(&repo, "local");
    let mut workspace = Workspace::new_record(
        "repo".into(),
        "work".into(),
        repo.clone(),
        Head::Branch(branch),
        WorkspaceState::Ready,
    );
    workspace.builds_on = Some(crate::forge::numbers::PullNumber::new(9));
    workspace.links.prs.push(LinkedItem {
        url: "https://forge.example/team/repo/pulls/9".parse()?,
        title: None,
    });

    let reviewed = pull_review_head(&workspace, &"main".into()).await?;

    assert_ne!(on_fork, local);
    assert_ne!(on_fork, on_origin);
    assert_eq!(reviewed, on_fork);
    Ok(())
}
