//! Checking a launch's new workspace before a start's pickers, as its start
//! settles it, short of fetching a PR's branches or creating anything.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Requester;
use anyhow::Result;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::launches::Launch;

use super::{Settled, Settling};
use crate::{
    model::Workspace,
    start_plan::Creation,
    {scope::Caller, workspace::NewWorktreeOptions},
};

impl Spaces {
    /// Settles as [`Self::workspace_placement`] does, short of fetching a
    /// PR's branches, with what a picker has yet to choose left open, and
    /// what holds its agent. Returns the existing workspace the start goes
    /// into instead, the one with the branch it names or that its issue
    /// reopens, and refuses one with an agent of its own the launch does not
    /// replace.
    pub(in crate::launches) async fn check_workspace_placement(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        let settling = self.settle_workspace(daemon, launch, false, caller).await?;
        (self.launch_blockers(daemon, launch, settling.agent_work(), caller)).await?;
        let workspace = self
            .check_settling(daemon, launch, settling, caller)
            .await?;
        if let Some(workspace) = &workspace {
            self.check_takes_worker(daemon, launch, workspace).await?;
        }
        Ok(workspace)
    }

    /// As [`Self::check_workspace_placement`] checks a start, without the
    /// agent. Returns the existing workspace it opens instead.
    pub(in crate::launches) async fn check_workspace_creation(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        let settling = self.settle_workspace(daemon, launch, false, caller).await?;
        self.check_settling(daemon, launch, settling, caller).await
    }

    /// The existing workspace the launch goes into, the one with the branch
    /// it names or that its issue reopens, without checking the workspace it
    /// would otherwise create.
    pub(in crate::launches) async fn opened_workspace(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        match self.settle_workspace(daemon, launch, false, caller).await? {
            Settling::New(settled) => self.reopened_workspace(daemon, &settled).await,
            Settling::Existing(workspace) => Ok(Some(*workspace)),
        }
    }

    /// Returns the existing workspace `settling` opens.
    async fn check_settling(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        settling: Settling,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        match settling {
            Settling::New(settled) => {
                let reopened = self.reopened_workspace(daemon, &settled).await?;
                (self.check_settled(daemon, launch, *settled, caller).await)?;
                Ok(reopened)
            }
            Settling::Existing(workspace) => Ok(Some(*workspace)),
        }
    }

    /// Such as the one an issue's earlier work left, found as opening the
    /// branch finds it.
    async fn reopened_workspace(
        &self,
        daemon: &dyn Daemon,
        settled: &Settled,
    ) -> Result<Option<Workspace>> {
        match &settled.creation.existing {
            Some(branch) => self.opening_owner(daemon, &settled.repo, branch).await,
            None => Ok(None),
        }
    }

    /// Refuses what creating it below its parent would refuse. A scoped
    /// `caller`'s copy is confined to its scope as the start confines it.
    async fn check_settled(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        Settled {
            repo, mut creation, ..
        }: Settled,
        caller: &Caller,
    ) -> Result<()> {
        // A scope that reaches every space copies any workspace, removed
        // ones too. The copy's source and the parent are refused together,
        // so that the command asks to reach both at once.
        let copied = match &mut creation.copy {
            Some(copy) if !caller.reaches_every_space() => {
                daemon
                    .coordination()
                    .copy_within(daemon.coordination_daemon(), caller, &mut copy.source)
                    .await
            }
            _ => Ok(()),
        };
        let placed = self.check_launch_parent(daemon, launch, Some(&repo.id), caller);
        OutsideReach::together([copied, placed.await])?;
        let repository: crate::repository::Selector = (&repo.id).into();
        let (branch, existing) = (creation.branch.as_deref(), creation.existing.as_deref());
        let mut options = worktree_options(&creation);
        // A base another machine settles the start for arrives only with
        // its launch, which carries the commits that machine has alone.
        if launch.forwarded.is_some() {
            options.base = None;
        }
        (self.check_creation(daemon, &repository, branch, existing, options)).await
    }
}

fn worktree_options(creation: &Creation) -> NewWorktreeOptions<'_> {
    NewWorktreeOptions {
        git_profile: creation.git_profile.as_deref(),
        path: creation.path.as_deref(),
        base: creation.base.as_deref(),
        disposable: creation.options.disposable,
    }
}
