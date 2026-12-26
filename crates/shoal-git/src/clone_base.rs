//! The base another clone of a repository, from the same `origin`, starts a
//! branch from for a revision this repository names: one it can fetch from
//! that remote, or else a commit this repository carries there in a bundle
//! of the history the origin lacks.
use std::path::Path;

use anyhow::{Context as _, Result};
use shoal_refs::CommitId;

use super::{FETCH_SAFE_ARGS, resolve_commit, resolve_named_commit, run_isolated};

const ORIGIN: &str = "origin";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneBase {
    pub base: String,
    pub branch: String,
}

pub async fn for_clone(repo: &Path, rev: &str) -> Result<Option<CloneBase>> {
    let (commit, name) = resolve_named_commit(repo, rev, run_isolated).await?;
    let remote = format!("refs/remotes/{ORIGIN}/");
    let branch = (name.strip_prefix("refs/heads/")).or(name.strip_prefix(remote.as_str()));
    if let Some(branch) = branch {
        let tracking = format!("{remote}{branch}");
        if resolve_commit(repo, &tracking, run_isolated).await.ok() == Some(commit.clone()) {
            let base = format!("{ORIGIN}/{branch}");
            let branch = branch.to_owned();
            return Ok(Some(CloneBase { base, branch }));
        }
    }
    let format = "--format=%(refname:strip=3)";
    let contains = ["for-each-ref", format, "--contains", commit.as_str()];
    let holding = run_isolated(repo, &[&contains[..], &[remote.as_str()]].concat()).await?;
    // The origin's HEAD names one of its branches, which a clone fetches
    // by that branch's name.
    let branch = (holding.lines()).find(|branch| !branch.is_empty() && *branch != "HEAD");
    Ok(branch.map(|branch| CloneBase {
        base: commit.to_string(),
        branch: branch.to_owned(),
    }))
}

pub async fn fetch_branch(repo: &Path, branch: &str) -> Result<()> {
    let refspec = format!("+refs/heads/{branch}:refs/remotes/{ORIGIN}/{branch}");
    let fetch = [FETCH_SAFE_ARGS, &["--", ORIGIN, refspec.as_str()]].concat();
    run_isolated(repo, &fetch).await.map(drop)
}

/// Whether the origin's `branch`, as this repository last fetched it, lacks
/// `commit`, which a bundle then has to carry.
pub async fn origin_lacks(repo: &Path, (commit, branch): (&CommitId, &str)) -> Result<bool> {
    let fetched = format!("refs/remotes/{ORIGIN}/{branch}");
    let Ok(tip) = resolve_commit(repo, &fetched, run_isolated).await else {
        return Ok(true);
    };
    Ok(!super::contains(repo, &tip, commit).await?)
}

pub async fn carried_commit(repo: &Path, rev: &str) -> Result<CommitId> {
    resolve_commit(repo, rev, run_isolated).await
}

const CARRIED: &str = "refs/shoal/carried/";

fn carried_reference(commit: &CommitId) -> String {
    format!("{CARRIED}{commit}")
}

pub async fn carried(repo: &Path) -> Result<Vec<CommitId>> {
    let refs = super::refs::list(repo, &[CARRIED]).await?;
    Ok((refs.into_iter())
        .map(|reference| reference.object.into())
        .collect())
}

/// Whether a branch of `repo` holds `commit`, which then stays reachable
/// without its carried ref; a checkpoint, which expires, does not.
pub async fn held_by_branch(repo: &Path, commit: &CommitId) -> Result<bool> {
    let format = "--format=%(refname)";
    let holding = [
        "for-each-ref",
        "--count=1",
        format,
        "--contains",
        commit.as_str(),
        "refs/heads/",
    ];
    Ok(!run_isolated(repo, &holding).await?.trim().is_empty())
}

pub async fn drop_carried(repo: &Path, commit: &CommitId) -> Result<()> {
    let reference = carried_reference(commit);
    run_isolated(repo, &["update-ref", "-d", &reference, commit.as_str()])
        .await
        .map(drop)
}

/// Bundles of the same commit at once each have their own ref.
pub async fn bundle_carried(
    repo: &Path,
    file: &Path,
    (commit, branch): (&CommitId, &str),
) -> Result<()> {
    let reference = format!("refs/shoal/carrying/{}", uuid::Uuid::new_v4());
    let file = file.to_str().context("bundle path is not UTF-8")?;
    run_isolated(repo, &["update-ref", &reference, commit.as_str()]).await?;
    let fetched = format!("refs/remotes/{ORIGIN}/{branch}");
    let bundle = [
        "bundle", "create", "--quiet", file, &reference, "--not", &fetched,
    ];
    let bundled = run_isolated(repo, &bundle).await;
    run_isolated(repo, &["update-ref", "-d", &reference]).await?;
    bundled.map(drop)
}

pub async fn fetch_carried(
    repo: &Path,
    file: &Path,
    (commit, branch): (&CommitId, &str),
) -> Result<()> {
    let path = file.to_str().context("bundle path is not UTF-8")?;
    let heads = run_isolated(repo, &["bundle", "list-heads", path]).await?;
    let bundled = (heads.lines()).find_map(|line| {
        line.split_once(' ')
            .filter(|(id, _)| *id == commit.as_str())
    });
    let (_, reference) = bundled.with_context(|| format!("the bundle holds no commit {commit}"))?;
    fetch_branch(repo, branch).await?;
    let refspec = format!("{reference}:{}", carried_reference(commit));
    let fetch = [FETCH_SAFE_ARGS, &["--", path, refspec.as_str()]].concat();
    run_isolated(repo, &fetch).await.map(drop)
}

#[cfg(test)]
mod tests;
