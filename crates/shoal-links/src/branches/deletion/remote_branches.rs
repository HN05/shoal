use std::{collections::HashSet, path::Path};

use anyhow::Result;
use shoal_forge_types::ForgeRepo;
use shoal_git as git;
use shoal_protocol::model::{Repository, Workspace};
use shoal_refs::BranchName;

pub(super) async fn in_use(
    checkout: &Repository,
    forge: &ForgeRepo,
    workspaces: &[Workspace],
) -> Result<HashSet<BranchName>> {
    let mut used = HashSet::new();
    for workspace in workspaces {
        let Some(local) = workspace.branch() else {
            continue;
        };
        let path = config_path(workspace, checkout);
        if let Some(branch) = push_destination(path, local, forge).await? {
            used.insert(branch);
        }
        if let Some(branch) = upstream(path, local, forge).await? {
            used.insert(branch);
        }
    }
    Ok(used)
}

fn config_path<'a>(workspace: &'a Workspace, checkout: &'a Repository) -> &'a Path {
    if workspace.checkout.is_pending() {
        &checkout.path
    } else {
        &workspace.path
    }
}

async fn push_destination(
    path: &Path,
    local: &BranchName,
    forge: &ForgeRepo,
) -> Result<Option<BranchName>> {
    let push = git::push_target(path, local).await?;
    if &push.branch == local {
        return Ok(None);
    }
    let urls = git::remote_push_urls(path, &push.remote).await?;
    Ok(urls
        .iter()
        .any(|url| points_to(url, forge))
        .then_some(push.branch))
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
        && name != local.as_str()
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
