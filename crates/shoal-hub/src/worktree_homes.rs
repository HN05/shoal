use anyhow::Result;
use shoal_protocol::hub::{
    link::{Call, Reply},
    worktrees::WorktreeHome,
};
use shoal_protocol::model::WorktreeSelector;

use crate::{Hub, daemon::Daemon, directory, membership};

impl Hub {
    /// The machine that is the home of the worktree `selector` names, this
    /// one included, as the hub lists it; none for a machine in no hub.
    pub async fn worktree_home(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
    ) -> Result<Option<WorktreeHome>> {
        if self.is_hub(daemon) {
            return self.local_worktree_home(daemon, selector).await;
        }
        if membership::load(&self.store.state()).is_none() {
            return Ok(None);
        }
        let worktree = selector.clone();
        match self.through_hub(Call::FindWorktree { worktree }).await? {
            Reply::Worktree(home) => Ok(home),
            reply => Err(crate::session::unexpected(reply)),
        }
    }

    pub(crate) async fn local_worktree_home(
        &self,
        daemon: &dyn Daemon,
        selector: &WorktreeSelector,
    ) -> Result<Option<WorktreeHome>> {
        let Some(found) = directory::worktrees::find(&self.store.state(), selector) else {
            return Ok(None);
        };
        let machine = self.local_member(daemon, &found.member).await?;
        Ok(machine.map(|machine| WorktreeHome {
            machine,
            worktree: found.worktree,
            number: found.number,
            origin: found.origin,
        }))
    }
}
