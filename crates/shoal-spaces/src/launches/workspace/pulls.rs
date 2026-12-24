use anyhow::{Context as _, Result};
use shoal_core::launches::workspace;
use shoal_refs::BranchName;

use crate::launches::repository::read_branches;
use crate::{
    forge::PullRequest,
    git,
    model::{Repository, Workspace},
    protocol::PullHead,
    start_plan::Creation,
};

pub async fn pull_creation(
    workspaces: &[Workspace],
    repo: &Repository,
    pull: PullRequest,
    creation: &mut Creation,
) -> Result<()> {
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
        creation.base = Some(fetch_pull_branch(repo, "base", &base.into()).await?);
    }
    creation.pr = Some(pull.url.into());
    Ok(())
}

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

pub async fn fork_head(repo: &Repository, pull: &PullRequest) -> Result<PullHead> {
    let reference = pull.head_ref.clone().with_context(|| {
        format!(
            "cannot open {} because the forge provides no Git ref for the fork's head",
            pull.number.selector()
        )
    })?;
    let commit = pull
        .head_commit
        .clone()
        .with_context(|| format!("{} reports no head commit", pull.number.selector()))?;
    let base = fetch_pull_branch(repo, "base", &pull.base).await?;
    Ok(PullHead {
        number: pull.number,
        reference,
        commit,
        base: Some(base),
    })
}

pub async fn fetch_pull_branch(
    repo: &Repository,
    role: &str,
    branch: &BranchName,
) -> Result<String> {
    shoal_refs::check_branch_name(branch.as_str())
        .with_context(|| format!("PR {role} {branch:?} is not a branch name"))?;
    let fetch = async {
        git::fetch::review_branch(&repo.path, branch)
            .await
            .with_context(|| format!("could not fetch the PR {role} {branch}"))
    };
    read_branches(repo, fetch).await
}

#[cfg(test)]
mod tests;
