use anyhow::Result;
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::progress::Blocker;
use shoal_protocol::space_names::SpaceSelector;

use crate::Spaces;
use crate::daemon::Daemon;
use crate::replicas::Whereabouts;

impl Spaces {
    /// The pool keeps the start while its number may pass to another space.
    pub(super) async fn copy_by_id(&self, daemon: &dyn Daemon, launch: &mut Launch) -> Result<()> {
        let Some(SpaceChoice::Space(selector)) = &launch.copy else {
            return Ok(());
        };
        let id = self.space_id_anywhere(daemon, selector).await?;
        launch.copy = Some(SpaceChoice::Space(SpaceSelector::Id(id)));
        Ok(())
    }

    /// The pool keeps the start while the numbers of the spaces and worktrees
    /// it reads may pass to others.
    pub(super) async fn reads_by_id(&self, daemon: &dyn Daemon, launch: &mut Launch) -> Result<()> {
        for read in &mut launch.reads {
            if read.given_id().is_none() {
                *read = SpaceSelector::Id(self.space_id_anywhere(daemon, read).await?);
            }
        }
        for read in &mut launch.read_worktrees {
            let id = match self.locate_worktree(daemon, read).await? {
                Whereabouts::Here(here) => here.id,
                Whereabouts::Elsewhere(elsewhere) => elsewhere.worktree,
            };
            *read = WorktreeSelector::Id(id);
        }
        Ok(())
    }

    /// Refused where that space is gone, which a later space may number alike.
    pub(super) async fn blockers_by_id(
        &self,
        daemon: &dyn Daemon,
        blockers: Vec<Blocker>,
    ) -> Result<Vec<String>> {
        let mut kept = Vec::new();
        for blocker in blockers {
            let selector = match &blocker {
                Blocker::Space(named) => SpaceSelector::parse(named).ok(),
                _ => None,
            };
            kept.push(match selector {
                Some(selector) if selector.given_id().is_none() => {
                    let id = self.space_id_anywhere(daemon, &selector).await?;
                    SpaceSelector::id(&id).to_string()
                }
                _ => blocker.to_string(),
            });
        }
        Ok(kept)
    }
}

#[cfg(test)]
mod tests;
