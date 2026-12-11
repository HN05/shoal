//! Listing spaces of both kinds: every space, or those at or below one,
//! each read in one transaction.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::SpaceId;

use crate::{
    model::{Space, Worktree},
    {chats, scope::Caller, workspace},
};

impl Spaces {
    /// The workspaces by name, then the chats in start order.
    pub async fn present_spaces(&self, daemon: &dyn Daemon) -> Result<Vec<Space>> {
        self.spaces_within(daemon, None).await
    }

    /// Every space without `root`. The workspaces by name, then the chats in
    /// start order, then those of this machine below `root` through spaces
    /// on other machines.
    pub async fn spaces_within(
        &self,
        daemon: &dyn Daemon,
        root: Option<&SpaceId>,
    ) -> Result<Vec<Space>> {
        let mut spaces = self.local_spaces_within(root).await?;
        if let Some(root) = root {
            for below in daemon.hub().reached_through_elsewhere(root).await {
                spaces.extend(self.local_spaces_within(Some(&below)).await?);
            }
        }
        Ok(spaces)
    }

    /// Walks only through this machine's spaces.
    async fn local_spaces_within(&self, root: Option<&SpaceId>) -> Result<Vec<Space>> {
        let (root, owner) = (root.cloned(), self.root_dir_owner());
        let records = self.records.clone();
        let recorded = self
            .store
            .read(move |tx| {
                let workspaces = workspace::workspaces_within(tx, &*records, root.as_ref())?;
                let mut recorded = (workspaces.into_iter())
                    .map(|workspace| {
                        let stored = crate::spaces::sessions::stored_agents(
                            tx.state(),
                            &*records,
                            &workspace.id,
                        )?;
                        Ok((Space::from(workspace), stored))
                    })
                    .collect::<Result<Vec<_>>>()?;
                recorded.extend(chats::recorded_within(
                    tx,
                    &*records,
                    &owner,
                    root.as_ref(),
                )?);
                Ok(recorded)
            })
            .await?;
        Ok(crate::spaces::sessions::with_agents(recorded))
    }

    /// The built-in spaces, space 0 and the system space below it, while
    /// `caller` answers yes to `question` for every space and so for space 0
    /// too.
    pub(crate) async fn built_in_spaces_in_reach(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Vec<Space>> {
        if daemon
            .coordination()
            .reach_root(daemon.coordination_daemon(), caller, question)
            .await?
            .is_some()
        {
            return Ok(Vec::new());
        }
        let (owner, records) = (self.root_dir_owner(), self.records.clone());
        let workdir = self.config.current().root_dir(&self.paths)?;
        (self.store)
            .read(move |db| chats::built_in_spaces(db, &*records, &owner, &workdir))
            .await
    }

    /// The spaces for which `caller` answers yes to `question`, with what
    /// each workspace's processes use, the turn state of the coordinator
    /// that does its work, and the job the runner runs there.
    pub async fn listed_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        question: Question,
    ) -> Result<Vec<Space>> {
        let mut spaces = daemon
            .coordination()
            .visible_spaces(daemon.coordination_daemon(), caller, question)
            .await?;
        self.load_usage(&mut spaces);
        self.load_coordinator_states(daemon, &mut spaces).await?;
        daemon.runner().attach_jobs(&mut spaces).await?;
        Ok(spaces)
    }

    /// From the latest sample.
    fn load_usage(&self, spaces: &mut [Space]) {
        for (id, worktree) in worktrees_mut(spaces) {
            worktree.usage = self.workspace_usage(id);
        }
    }
}

pub fn worktrees_mut(spaces: &mut [Space]) -> impl Iterator<Item = (&SpaceId, &mut Worktree)> {
    spaces
        .iter_mut()
        .filter_map(|Space { id, repository, .. }| {
            Some((&*id, repository.as_mut()?.worktree.as_mut()?))
        })
}
