//! Opening a PR's head branch in a workspace: the workspace that owns it,
//! else the pushed branch or a fork's head, with the branches it compares
//! against fetched through Git.
use anyhow::{Context as _, Result};
use shoal_core::launches::workspace;
use shoal_refs::BranchName;

use crate::{
    forge::PullRequest,
    git,
    model::{Repository, Workspace},
    protocol::PullHead,
    start_plan::Creation,
};

/// Reopen the workspace that owns the PR's head branch, or open the pushed
/// branch compared against the PR's base; either way the PR is linked.
/// `workspaces` are those the caller sees.
pub async fn pull_creation(
    workspaces: &[Workspace],
    repo: &Repository,
    pull: PullRequest,
    creation: &mut Creation,
) -> Result<()> {
    // Without a name of its own, a new workspace takes the PR's title.
    (creation.options.name).get_or_insert_with(|| {
        shoal_protocol::space_names::SpaceName::derive(&pull.title, "workspace")
    });
    if pull.fork {
        workspace::ensure_fork_opens(&pull, creation)?;
        creation.pull_head = Some(fork_head(repo, &pull).await?);
        creation.pr = Some(pull.url.into());
        return Ok(());
    }
    let owned = pull_head_settled(workspaces, repo, &pull, creation);
    if !owned && creation.base.is_none() {
        let base = pull.base.as_str();
        creation.base = Some(fetch_pull_branch(&repo.path, "base", &base.into()).await?);
    }
    creation.pr = Some(pull.url.into());
    Ok(())
}

/// Settle `creation` on the head branch of `pull`, a PR from `repo`'s own
/// origin, without fetching: the local branch of the one of `workspaces`
/// that owns it, which reopens, else the pushed branch; returns whether a
/// workspace owns it.
pub fn pull_head_settled(
    workspaces: &[Workspace],
    repo: &Repository,
    pull: &PullRequest,
    creation: &mut Creation,
) -> bool {
    let owned = workspaces.iter().any(|workspace| {
        workspace.repository_id() == &repo.id
            && workspace.branch().map(BranchName::as_str) == Some(pull.head.as_str())
    });
    creation.existing = Some(match owned {
        true => pull.head.as_str().to_owned(),
        false => git::remote_ref("origin", pull.head.as_str()),
    });
    owned
}

/// The head of `pull`, a PR from a fork in `repo`, which only the ref the
/// forge serves it under reaches, with its base branch fetched for its
/// workspace's diff to compare with.
pub async fn fork_head(repo: &Repository, pull: &PullRequest) -> Result<PullHead> {
    let reference = pull.head_ref.clone().with_context(|| {
        format!(
            "PR #{} comes from a fork, and its forge serves no ref for a fork's head, so Shoal cannot open it",
            pull.number
        )
    })?;
    let commit = pull
        .head_commit
        .clone()
        .with_context(|| format!("PR #{} reports no head commit", pull.number))?;
    let base = fetch_pull_branch(&repo.path, "base", &pull.base).await?;
    Ok(PullHead {
        number: pull.number,
        reference,
        commit,
        base: Some(base),
    })
}

/// Fetch the PR's `role` branch, such as its base, into the checkout at
/// `path`, returning the ref it is fetched to.
pub async fn fetch_pull_branch(
    path: &std::path::Path,
    role: &str,
    branch: &BranchName,
) -> Result<String> {
    shoal_refs::check_branch_name(branch.as_str())
        .with_context(|| format!("PR {role} {branch:?} is not a branch name"))?;
    git::fetch::review_branch(path, branch)
        .await
        .with_context(|| format!("could not fetch the PR {role} {branch}"))
}
