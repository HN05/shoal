//! Where a PR from a workspace's branch has its head: the branch plain
//! `git push` updates, in the repository its push remote names.
use anyhow::{Context, Result, ensure};
use shoal_forge_types::{ForgeRepo, items::item::Item};
use shoal_git as git;
use shoal_protocol::model::Workspace;
use shoal_refs::BranchName;

/// The head a PR from the local `branch` of `worktree` has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullHead {
    /// The branch a push of the local branch updates.
    pub branch: BranchName,
    /// `owner/repository` of the fork the branch's push remote names, or
    /// `None` when it pushes to the PR's own repository.
    pub repository: Option<String>,
}

/// Where a PR on `forge` from `branch` has its head. A remote is named by
/// where it fetches from, as `origin` is, whatever its push URL.
pub async fn pull_head(
    worktree: &std::path::Path,
    branch: &BranchName,
    forge: &ForgeRepo,
) -> Result<PullHead> {
    let target = git::push_target(worktree, branch).await?;
    let remote = &target.remote;
    let url = git::remote_url(worktree, remote).await?;
    // A push remote on the PR's host is a repository of the PR's forge.
    let pushed = ForgeRepo::parse_linked(url.trim(), &[forge.kind()])
        .with_context(|| format!("the branch's push remote {remote} is not a forge repository"))?;
    let repository = match pushed == *forge {
        true => None,
        false => {
            ensure!(
                pushed.host == forge.host,
                "the branch's push remote {remote} is on {}, so a PR on {} cannot have it as its head",
                pushed.host,
                forge.host
            );
            Some(pushed.path)
        }
    };
    Ok(PullHead {
        branch: target.branch,
        repository,
    })
}

/// The branch a push of the workspace's branch updates.
pub async fn pushed_branch(workspace: &Workspace) -> Result<BranchName> {
    let branch = workspace.require_branch("pushing")?;
    Ok(git::push_target(&workspace.path, branch).await?.branch)
}

/// Refuse a PR whose head is not the branch the workspace's branch pushes
/// to.
pub async fn ensure_branch_head(workspace: &Workspace, item: &Item) -> Result<()> {
    let pushed = pushed_branch(workspace).await?;
    ensure!(
        item.pr.as_ref().is_some_and(|pr| pr.head == pushed),
        "{} does not have the workspace branch's {pushed} as its head",
        item.url
    );
    Ok(())
}

#[cfg(test)]
mod tests;
