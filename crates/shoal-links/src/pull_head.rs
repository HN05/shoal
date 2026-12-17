use anyhow::{Context, Result, ensure};
use shoal_forge_types::{ForgeRepo, items::item::Item};
use shoal_git as git;
use shoal_protocol::model::Workspace;
use shoal_refs::BranchName;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullHead {
    pub branch: BranchName,
    pub repository: Option<String>,
}

pub async fn pull_head(
    worktree: &std::path::Path,
    branch: &BranchName,
    forge: &ForgeRepo,
) -> Result<PullHead> {
    let target = git::push_target(worktree, branch).await?;
    let remote = &target.remote;
    let url = git::remote_url(worktree, remote).await?;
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

pub async fn pushed_branch(workspace: &Workspace) -> Result<BranchName> {
    let branch = workspace.require_branch("pushing")?;
    Ok(git::push_target(&workspace.path, branch).await?.branch)
}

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
