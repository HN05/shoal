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
        if let Some(branch) = push_destination(workspace, local, checkout, forge).await? {
            used.insert(branch);
        }
        if let Some(branch) = upstream(checkout, local, forge).await? {
            used.insert(branch);
        }
    }
    Ok(used)
}

async fn push_destination(
    workspace: &Workspace,
    local: &BranchName,
    checkout: &Repository,
    forge: &ForgeRepo,
) -> Result<Option<BranchName>> {
    let path = if workspace.checkout.is_pending() {
        &checkout.path
    } else {
        &workspace.path
    };
    let push = git::push_target(path, local).await?;
    if &push.branch != local && points_to(path, &push.remote, forge).await? {
        return Ok(Some(push.branch));
    }
    Ok(None)
}

async fn upstream(
    checkout: &Repository,
    local: &BranchName,
    forge: &ForgeRepo,
) -> Result<Option<BranchName>> {
    let reference = git::local_ref(local);
    if git::ref_exists(&checkout.path, &reference).await?
        && let Some((remote, reference)) = git::upstream::branch(checkout, &reference).await?
        && let Some(name) = git::strip_local(&reference)
        && name != local.as_str()
        && points_to(&checkout.path, &remote, forge).await?
    {
        return Ok(Some(name.into()));
    }
    Ok(None)
}

async fn points_to(path: &Path, remote: &str, forge: &ForgeRepo) -> Result<bool> {
    let Some(url) = git::configured_remote_url(path, remote).await? else {
        return Ok(false);
    };
    Ok(ForgeRepo::parse_linked(&url, &[forge.kind()]).is_ok_and(|repo| &repo == forge))
}
