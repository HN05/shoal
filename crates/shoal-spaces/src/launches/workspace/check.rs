use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Requester;
use anyhow::Result;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::launches::Launch;

use crate::{
    launches::home::{Reading, Settling},
    model::{Repository, Workspace},
    start_plan::Creation,
    {scope::Caller, workspace::NewWorktreeOptions},
};

impl Spaces {
    pub(in crate::launches) async fn opened_workspace(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        let settling = self.settle_workspace(daemon, launch, Reading::Check, caller);
        match settling.await? {
            Settling::New(settled) => match (&settled.repo, &settled.creation) {
                (Some(repo), Some(creation)) => {
                    self.reopened_workspace(daemon, repo, creation).await
                }
                _ => Ok(None),
            },
            Settling::Existing(workspace) => Ok(Some(*workspace)),
        }
    }

    pub(in crate::launches) async fn reopened_workspace(
        &self,
        daemon: &dyn Daemon,
        repo: &Repository,
        creation: &Creation,
    ) -> Result<Option<Workspace>> {
        match &creation.existing {
            Some(branch) => self.opening_owner(daemon, repo, branch).await,
            None => Ok(None),
        }
    }

    pub(in crate::launches) async fn check_new_worktree(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        (repo, mut creation): (Repository, Creation),
        caller: &Caller,
    ) -> Result<()> {
        // A scope that reaches every space copies any workspace, removed
        // ones too. The copy's source and the parent are refused together,
        // so that the command asks to reach both at once.
        let copied = match &mut creation.copy {
            Some(copy) if !caller.controls_every_space() => {
                self.copy_within(daemon, caller, &mut copy.source).await
            }
            _ => Ok(()),
        };
        let placed = self.check_launch_parent(daemon, launch, Some(&repo.id), caller);
        OutsideReach::together([copied, placed.await])?;
        let repository: crate::repository::Selector = (&repo.id).into();
        let (branch, existing) = (creation.branch.as_deref(), creation.existing.as_deref());
        let mut options = worktree_options(&creation);
        if !checks_base_now(launch) {
            options.base = None;
        }
        (self.check_creation(daemon, &repository, branch, existing, options)).await
    }
}

/// A base another machine settles the start for arrives only with its launch,
/// which carries the commits that machine has alone. A blocked start's base
/// resolves once its worktree is created, after its blockers clear.
fn checks_base_now(launch: &Launch) -> bool {
    launch.forwarded.is_none() && launch.blockers.is_empty()
}

fn worktree_options(creation: &Creation) -> NewWorktreeOptions<'_> {
    NewWorktreeOptions {
        git_profile: creation.git_profile.as_deref(),
        path: creation.path.as_deref(),
        base: creation.base.as_deref(),
        disposable: creation.options.disposable,
    }
}

#[cfg(test)]
mod tests;
