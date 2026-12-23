use anyhow::{Context, Result};
use shoal_refs::BranchName;

pub use crate::model::Branch;
use std::path::Path;

pub trait BranchExt {
    fn selector(&self) -> String;
}

impl BranchExt for Branch {
    fn selector(&self) -> String {
        match &self.remote {
            Some(remote) => crate::remote_ref(remote, self.name.as_str()),
            None => crate::local_ref(&self.name.clone()),
        }
    }
}

pub async fn ensure_not_checked_out(repo: &std::path::Path, name: &BranchName) -> Result<()> {
    refuse_checkout(name, crate::checkout_of(repo, name, crate::run).await?)
}

pub fn refuse_checkout(name: &BranchName, checkout: Option<crate::Worktree>) -> Result<()> {
    if let Some(tree) = checkout {
        anyhow::bail!(
            "branch {name} is already checked out at {}; Shoal cannot create another worktree for it; use shoal worktree add --adopt for an unmanaged linked worktree",
            tree.path.display()
        );
    }
    Ok(())
}

/// Local branches and advertised remote heads, including never-fetched branches.
pub async fn list(repo: &Path) -> Result<Vec<Branch>> {
    let local = crate::refs::list(repo, &[crate::LOCAL_REFS]).await?;
    let mut branches: Vec<_> = (local.iter())
        .filter_map(|reference| crate::strip_local(&reference.name))
        .map(|name| Branch {
            name: name.into(),
            remote: None,
        })
        .collect();
    for remote in crate::remote_names(repo).await? {
        let heads = crate::run_isolated(repo, &["ls-remote", "--heads", "--", &remote])
            .await.with_context(|| format!("could not list branches from {remote}; use --branch <local-branch> to work offline"))?;
        branches.extend(heads.lines().filter_map(|line| {
            let (_, reference) = line.split_once('\t')?;
            Some(Branch {
                name: crate::strip_local(reference)?.into(),
                remote: Some(remote.clone()),
            })
        }));
    }
    Ok(branches)
}

pub async fn upstream_ref(repo: &Path, name: &BranchName) -> Result<String> {
    let upstream = crate::remotes::upstream(repo, &crate::local_ref(name)).await?;
    Ok(upstream
        .map(|upstream| upstream.tracking)
        .unwrap_or_default())
}

pub async fn tracking_ref(path: &Path, default: &BranchName) -> Result<Option<String>> {
    let tracking = upstream_ref(path, default).await?;
    let tracking = tracking.trim();
    if tracking.is_empty() {
        return Ok(None);
    }
    Ok(match crate::ref_exists(path, tracking).await? {
        true => Some(tracking.to_owned()),
        false => None,
    })
}

pub async fn track(repo: &Path, branch: &BranchName, tracking: &str) -> Result<String> {
    let args = ["branch", "--track", "--", branch.as_str(), tracking];
    crate::run_isolated(repo, &args).await
}
