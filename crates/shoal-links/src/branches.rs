mod deletion;

use std::path::Path;

use anyhow::Result;
use futures_util::{StreamExt, TryStreamExt, stream};
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::{
    branches::BranchRequests, repo::default_branch::DefaultBranchRequests,
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    branches::{ForgeBranch, OpenPull},
};
use shoal_git as git;
use shoal_protocol::{
    branches::{BranchSpace, ListedBranch, SpaceWork},
    model::{Repository, Workspace},
    protocol::RepoTarget,
};
use shoal_refs::{BranchName, CommitId, is_merge_queue_branch};

use crate::{Links, daemon::Daemon, place::Access, target::ForgeTarget};

const CHECKS_AT_ONCE: usize = 8;

pub struct ReadBranches {
    pub forge: ForgeRepo,
    pub account: Account,
    pub checkout: Option<Repository>,
    pub listed: Vec<ListedBranch>,
    pub pulls: Vec<OpenPull>,
}

struct Context<'a> {
    default: &'a BranchName,
    pulls: &'a [OpenPull],
    checkout: Option<&'a Repository>,
    workspaces: &'a [Workspace],
}

impl Links {
    pub async fn list_branches(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        merged: Option<bool>,
        caller: &Caller,
    ) -> Result<Vec<ListedBranch>> {
        let read = (self.read_branches(daemon, target, Access::Read, caller)).await?;
        let wanted = |branch: &ListedBranch| merged.is_none() || branch.merged == merged;
        Ok(read.listed.into_iter().filter(wanted).collect())
    }

    pub async fn read_branches(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        access: Access,
        caller: &Caller,
    ) -> Result<ReadBranches> {
        let target = (self.forge_target(daemon, target, None, access, caller)).await?;
        let checkout = target_checkout(daemon, &target).await?;
        let (forge, account) = (target.into_forge()?, self.forges.account(caller.actor()));
        let (branches, pulls, default) = tokio::try_join!(
            forge.branches(&account),
            forge.open_pulls(&account),
            forge.default_branch(&account),
        )?;
        let branches = without_queue_branches(branches);
        let workspaces = checkout_workspaces(daemon, checkout.as_ref()).await?;
        let context = Context {
            default: &BranchName::from(default),
            pulls: &pulls,
            checkout: checkout.as_ref(),
            workspaces: &workspaces,
        };
        let listed = context.describe_all(branches).await?;
        Ok(ReadBranches {
            forge,
            account,
            checkout,
            listed,
            pulls,
        })
    }
}

/// A merge queue's branches belong to the queue alone, so no listing
/// offers them, such as for deletion.
fn without_queue_branches(branches: Vec<ForgeBranch>) -> Vec<ForgeBranch> {
    (branches.into_iter())
        .filter(|branch| !is_merge_queue_branch(branch.name.as_str()))
        .collect()
}

async fn checkout_workspaces(
    daemon: &dyn Daemon,
    checkout: Option<&Repository>,
) -> Result<Vec<Workspace>> {
    match checkout {
        Some(checkout) => {
            daemon
                .repositories()
                .repository_workspaces(&checkout.id)
                .await
        }
        None => Ok(Vec::new()),
    }
}

async fn target_checkout(daemon: &dyn Daemon, target: &ForgeTarget) -> Result<Option<Repository>> {
    match target.own_place() {
        Some(place) => Ok(Some(
            daemon
                .repositories()
                .repository(place.repository_id())
                .await?,
        )),
        None => Ok(None),
    }
}

impl Context<'_> {
    async fn describe_all(&self, branches: Vec<ForgeBranch>) -> Result<Vec<ListedBranch>> {
        stream::iter(branches)
            .map(|branch| describe(branch, self))
            .buffered(CHECKS_AT_ONCE)
            .try_collect()
            .await
    }
}

async fn describe(branch: ForgeBranch, context: &Context<'_>) -> Result<ListedBranch> {
    let merged = match context.checkout {
        Some(checkout) => default_has(&checkout.path, &branch.head, context.default).await?,
        None => None,
    };
    let open_prs = (context.pulls.iter())
        .filter(|pull| !pull.fork && pull.head == branch.name)
        .map(|pull| pull.number)
        .collect();
    let owner =
        (context.workspaces.iter()).find(|workspace| workspace.branch() == Some(&branch.name));
    let space = match owner {
        Some(workspace) => Some(branch_space(workspace, &branch.name, context).await?),
        None => None,
    };
    Ok(ListedBranch {
        default: &branch.name == context.default,
        branch,
        merged,
        open_prs,
        space,
    })
}

async fn default_has(path: &Path, head: &CommitId, default: &BranchName) -> Result<Option<bool>> {
    let default = git::local_ref(default);
    if !git::ref_exists(path, &default).await? || !git::has_commit(path, head.as_str()).await? {
        return Ok(None);
    }
    let merged = git::status::merged_into(path, head.as_str(), &default).await?;
    Ok(Some(merged))
}

async fn branch_space(
    workspace: &Workspace,
    branch: &BranchName,
    context: &Context<'_>,
) -> Result<BranchSpace> {
    let state = if workspace.done() {
        SpaceWork::Done
    } else if local_merged(branch, context).await? == Some(true) {
        SpaceWork::Merged
    } else {
        SpaceWork::Active
    };
    Ok(BranchSpace {
        id: workspace.id.clone(),
        number: workspace.number,
        name: workspace.name.clone(),
        state,
    })
}

async fn local_merged(branch: &BranchName, context: &Context<'_>) -> Result<Option<bool>> {
    let Some(checkout) = context.checkout else {
        return Ok(None);
    };
    match git::status::local_branch_commit(&checkout.path, branch).await? {
        Some(local) => default_has(&checkout.path, &local, context.default).await,
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
