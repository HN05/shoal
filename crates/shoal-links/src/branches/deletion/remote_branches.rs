use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use anyhow::Result;
use shoal_forge_types::ForgeRepo;
use shoal_git as git;
use shoal_protocol::model::Workspace;
use shoal_refs::BranchName;

use crate::daemon::Daemon;

pub(super) async fn in_use(
    daemon: &dyn Daemon,
    forge: &ForgeRepo,
    candidates: &HashSet<&BranchName>,
) -> Result<HashSet<BranchName>> {
    let mut used = HashSet::new();
    if candidates.is_empty() {
        return Ok(used);
    }
    for workspace in daemon.spaces().workspaces_within(None).await? {
        let Some(local) = workspace.branch() else {
            continue;
        };
        let path = config_path(daemon, &workspace).await?;
        for remote in git::workspace_push_remotes(&path, local).await? {
            used.extend(push_destinations(&path, &remote, local, forge, candidates).await?);
        }
        if let Some(branch) = upstream(&path, local, forge).await? {
            used.insert(branch);
        }
    }
    Ok(used)
}

async fn config_path(daemon: &dyn Daemon, workspace: &Workspace) -> Result<PathBuf> {
    if workspace.checkout.is_pending() {
        let checkout = daemon
            .repositories()
            .repository(workspace.repository_id())
            .await?;
        Ok(checkout.path)
    } else {
        Ok(workspace.path.clone())
    }
}

async fn push_destinations(
    path: &Path,
    remote: &str,
    local: &BranchName,
    forge: &ForgeRepo,
    candidates: &HashSet<&BranchName>,
) -> Result<Vec<BranchName>> {
    let mut mapped = git::mapped_push_branches(path, remote, local).await?;
    if mapped.is_empty() {
        mapped.push(local.clone());
    }
    mapped.retain(|branch| candidates.contains(branch));
    if mapped.is_empty() || git::configured_remote_url(path, remote).await?.is_none() {
        return Ok(Vec::new());
    }
    let urls = git::remote_push_urls(path, remote).await?;
    if urls.iter().any(|url| points_to(url, forge)) {
        Ok(mapped)
    } else {
        Ok(Vec::new())
    }
}

async fn upstream(
    path: &Path,
    local: &BranchName,
    forge: &ForgeRepo,
) -> Result<Option<BranchName>> {
    let reference = git::local_ref(local);
    if git::ref_exists(path, &reference).await?
        && let Some((remote, reference)) = git::upstream::branch_at(path, &reference).await?
        && let Some(name) = git::strip_local(&reference)
        && let Some(url) = git::configured_remote_url(path, &remote).await?
        && points_to(&url, forge)
    {
        return Ok(Some(name.into()));
    }
    Ok(None)
}

fn points_to(url: &str, forge: &ForgeRepo) -> bool {
    ForgeRepo::parse_linked(url, &[forge.kind()]).is_ok_and(|repo| &repo == forge)
}
