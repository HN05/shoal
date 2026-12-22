//! Finding a repository's default branch from its remote's HEAD, never a
//! guessed spelling such as `main`.
use std::path::Path;

use anyhow::{Context, Result, ensure};
use shoal_refs::BranchName;

#[derive(Debug, Clone, Copy)]
pub enum DefaultBranchLookup {
    Cached,
    Discover,
}

fn default_remote(remotes: &[String]) -> Result<Option<&str>> {
    if remotes.is_empty() {
        return Ok(None);
    }
    if remotes.iter().any(|remote| remote == "origin") {
        return Ok(Some("origin"));
    }
    ensure!(
        remotes.len() == 1,
        "repository default remote is ambiguous (no origin); select a starting ref with --base"
    );
    Ok(Some(&remotes[0]))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultBranch {
    pub remote: Option<String>,
    pub name: BranchName,
}

pub async fn resolve(repo: &Path, lookup: DefaultBranchLookup) -> Result<BranchName> {
    Ok(locate(repo, lookup).await?.name)
}

/// Read cached remote HEAD. Branch refresh may discover and cache a missing one;
/// cleanup only reads local metadata and never contacts a remote.
pub async fn locate(repo: &Path, lookup: DefaultBranchLookup) -> Result<DefaultBranch> {
    locate_among(repo, &crate::remote_names(repo).await?, lookup).await
}

pub async fn locate_among(
    repo: &Path,
    remotes: &[String],
    lookup: DefaultBranchLookup,
) -> Result<DefaultBranch> {
    let Some(remote) = default_remote(remotes)? else {
        let head = crate::head_branch(repo)
            .await
            .context("local repository has no default branch; select a starting ref with --base")?;
        let name = head.context("repository HEAD does not name a local branch")?;
        return Ok(DefaultBranch { remote: None, name });
    };
    let name = remote_head(repo, remote, lookup).await?;
    Ok(DefaultBranch {
        remote: Some(remote.to_owned()),
        name,
    })
}

/// The default branch as the remote HEAD that `repo` last fetched names, or
/// `None` while no fetch has recorded it. Unlike `locate`, it never reports
/// a missing remote HEAD as an error.
pub async fn fetched(repo: &Path) -> Result<Option<DefaultBranch>> {
    let remotes = crate::remote_names(repo).await?;
    let Some(remote) = default_remote(&remotes)? else {
        return Ok(Some(
            locate_among(repo, &remotes, DefaultBranchLookup::Cached).await?,
        ));
    };
    let name = cached_remote_head(repo, remote).await?;
    Ok(name.map(|name| DefaultBranch {
        remote: Some(remote.to_owned()),
        name,
    }))
}

async fn cached_remote_head(repo: &Path, remote: &str) -> Result<Option<BranchName>> {
    let head = crate::remote_ref(remote, "HEAD");
    let prefix = crate::remote_ref(remote, "");
    let target = crate::refs::symbolic_target(repo, &head).await?;
    Ok(target.and_then(|target| Some(target.strip_prefix(&prefix)?.into())))
}

async fn remote_head(repo: &Path, remote: &str, lookup: DefaultBranchLookup) -> Result<BranchName> {
    if let Some(branch) = cached_remote_head(repo, remote).await? {
        return Ok(branch);
    }
    let head = crate::remote_ref(remote, "HEAD");
    ensure!(
        matches!(lookup, DefaultBranchLookup::Discover),
        "repository default branch is unknown; refresh {remote}/HEAD with git remote set-head"
    );
    let advertised = crate::run_isolated(repo, &["ls-remote", "--symref", "--", remote, "HEAD"])
        .await
        .with_context(|| {
            format!(
                "discover {remote}'s default branch; use --base to select a starting point explicitly"
            )
        })?;
    let branch = advertised
        .lines()
        .find_map(|line| crate::strip_local(line.strip_prefix("ref: ")?)?.strip_suffix("\tHEAD"))
        .context(
            "remote HEAD does not advertise a default branch; select a starting ref with --base",
        )?;
    crate::run(
        repo,
        &["symbolic-ref", &head, &crate::remote_ref(remote, branch)],
    )
    .await?;
    Ok(branch.into())
}

#[cfg(test)]
mod tests;
