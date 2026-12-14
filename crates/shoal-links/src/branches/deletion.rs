//! Deleting branches on the forge, each only at the commit it was read at.
//! `docs/design/forge.md` says which branches go.
mod merged;
mod remote_branches;

use anyhow::{Context, Result, bail};
use shoal_daemon_base::{callers::Caller, permitted_actions::Action};
use shoal_forge::branches::BranchRequests;
use shoal_forge_types::branches::OpenPull;
use shoal_git as git;
use shoal_protocol::{
    branches::{BranchDeletion, DeletedBranch, ListedBranch, SpaceWork},
    config::permissions::PermissionKey,
    model::{BranchTarget, Repository},
    protocol::RepoTarget,
};
use shoal_refs::BranchName;
use shoal_selectors::Selector;

use super::ReadBranches;
use crate::{Links, daemon::Daemon, place::Access};

impl Links {
    pub async fn plan_merged_branch_deletion(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        caller: &Caller,
    ) -> Result<Vec<BranchTarget>> {
        let read = self
            .read_branches(daemon, target, Access::Change, caller)
            .await?;
        let Some(checkout) = &read.checkout else {
            return Ok(Vec::new());
        };
        Ok(merged_plan(daemon, &read, checkout).await?.targets)
    }

    pub async fn delete_branches(
        &self,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        deletion: &BranchDeletion,
        caller: &Caller,
    ) -> Result<Vec<DeletedBranch>> {
        let read = (self.read_branches(daemon, target, Access::Change, caller)).await?;
        let doomed = deletable(daemon, &read, deletion, caller).await?;
        ensure_unmoved(&read, &doomed).await?;
        authorize_deletions(daemon, &read, &doomed, caller).await?;
        delete_checked(&read, &doomed, self.config.inherited()).await
    }
}

async fn merged_plan<'a>(
    daemon: &dyn Daemon,
    read: &'a ReadBranches,
    checkout: &Repository,
) -> Result<merged::Plan<'a>> {
    let candidates = read
        .listed
        .iter()
        .filter(|row| merged::eligible(row, &read.pulls))
        .map(|row| &row.branch.name)
        .collect();
    let used = remote_branches::in_use(daemon, &read.forge, &candidates).await?;
    Ok(merged::plan(&checkout.id, &read.listed, &read.pulls, &used))
}

async fn deletable<'a>(
    daemon: &dyn Daemon,
    read: &'a ReadBranches,
    deletion: &BranchDeletion,
    caller: &Caller,
) -> Result<Vec<&'a ListedBranch>> {
    match deletion {
        BranchDeletion::Named { branches, force } => {
            named(daemon, read, branches, *force, caller).await
        }
        BranchDeletion::Merged(digest) => {
            let checkout = read
                .checkout
                .as_ref()
                .context("the repository is no longer registered")?;
            merged_plan(daemon, read, checkout).await?.confirmed(digest)
        }
    }
}

async fn named<'a>(
    daemon: &dyn Daemon,
    read: &'a ReadBranches,
    names: &[BranchName],
    force: bool,
    caller: &Caller,
) -> Result<Vec<&'a ListedBranch>> {
    let mut doomed: Vec<&ListedBranch> = Vec::new();
    let mut refusals = Vec::new();
    for name in names {
        if doomed.iter().any(|branch| &branch.branch.name == name) {
            continue;
        }
        let Some(branch) = read
            .listed
            .iter()
            .find(|branch| &branch.branch.name == name)
        else {
            refusals.push(format!("{name}: no such branch on the forge"));
            continue;
        };
        match refusal(daemon, read, branch, force, caller).await? {
            Some(refusal) => refusals.push(format!("{name}: {refusal}")),
            None => doomed.push(branch),
        }
    }
    if !refusals.is_empty() {
        bail!(
            "deleted no branch; shoal branch ls shows what keeps each:\n  {}",
            refusals.join("\n  ")
        );
    }
    Ok(doomed)
}

fn protection(branch: &ListedBranch, pulls: &[OpenPull]) -> Option<String> {
    let name = &branch.branch.name;
    if branch.default {
        return Some("it is the default branch".into());
    }
    if branch.branch.protected {
        return Some("the forge protects it".into());
    }
    if let Some(pull) = pulls.iter().find(|pull| pull.joins(name)) {
        let pull = pull.number.selector();
        return Some(format!(
            "it is the head or base of {pull}, which is open; merge or close it first"
        ));
    }
    None
}

async fn refusal(
    daemon: &dyn Daemon,
    read: &ReadBranches,
    branch: &ListedBranch,
    force: bool,
    caller: &Caller,
) -> Result<Option<String>> {
    if let Some(reason) = protection(branch, &read.pulls) {
        return Ok(Some(reason));
    }
    if let Some(space) = &branch.space
        && space.state == SpaceWork::Active
        && !daemon.scope().controls(caller, &space.id).await?
    {
        let (number, space) = (space.number, &space.name);
        return Ok(Some(format!(
            "it is the branch of space {number} {space}, whose work goes on outside your \
                 scope; ask the user to delete it",
            number = Selector::from(number)
        )));
    }
    Ok(match (branch.merged, force) {
        (Some(true), _) | (_, true) => None,
        (Some(false), false) => {
            Some("the default branch lacks its changes; --force deletes it anyway".into())
        }
        (None, false) => Some(
            "Shoal cannot tell whether the default branch has its changes; --force deletes \
                 it anyway"
                .into(),
        ),
    })
}

/// Let `caller` delete `doomed` as its `push` permission allows:
/// at once, once an approval of each at the commit it points to lets it, or
/// not at all.
async fn authorize_deletions(
    daemon: &dyn Daemon,
    read: &ReadBranches,
    doomed: &[&ListedBranch],
    caller: &Caller,
) -> Result<()> {
    let repository = read.checkout.as_ref().map(|checkout| checkout.id.clone());
    (daemon
        .permissions()
        .refuse_denied(caller, PermissionKey::Push, repository.as_ref()))
    .await?;
    let actions = (doomed.iter())
        .map(|branch| deletion(read, branch))
        .collect();
    daemon
        .permissions()
        .authorize_actions(caller, actions)
        .await
}

/// Refuse every one of `doomed` before any is deleted, or any approval used,
/// once one of them no longer points to the commit `read` read it at.
async fn ensure_unmoved(read: &ReadBranches, doomed: &[&ListedBranch]) -> Result<()> {
    for branch in doomed {
        let (name, head) = (&branch.branch.name, &branch.branch.head);
        let unmoved = read.forge.ensure_branch_at(&read.account, name, head).await;
        unmoved.context("deleted no branch")?;
    }
    Ok(())
}

/// Delete each of `doomed` in turn, as `read`'s account, only at the
/// commit `read` read it at, stopping at the first that fails. The daemon,
/// which inherited `inherited`, runs Git.
async fn delete_checked(
    read: &ReadBranches,
    doomed: &[&ListedBranch],
    inherited: &shoal_core::env::Environment,
) -> Result<Vec<DeletedBranch>> {
    let login = read.account.git_login(&read.forge).await?;
    let url = read.forge.git_url();
    let mut deleted = Vec::new();
    for branch in doomed {
        let (name, head) = (&branch.branch.name, &branch.branch.head);
        git::remote_deletion::delete_at(&url, name, (head, &login), inherited).await?;
        deleted.push(DeletedBranch {
            name: name.clone(),
            head: head.clone(),
        });
    }
    Ok(deleted)
}

/// Deleting `branch` of `read` at the commit it points to, as the `push`
/// permission governs it.
fn deletion(read: &ReadBranches, branch: &ListedBranch) -> Action {
    let (name, head) = (&branch.branch.name, &branch.branch.head);
    let path = &read.forge.path;
    let action = Action::new(
        PermissionKey::Push,
        format!("delete branch {name} at {head} in {path}"),
    );
    match &read.checkout {
        Some(checkout) => action.in_repository(checkout.id.clone()),
        None => action,
    }
}
