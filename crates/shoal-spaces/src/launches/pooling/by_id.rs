use anyhow::Result;
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::progress::Blocker;
use shoal_protocol::space_names::SpaceSelector;

use crate::Spaces;
use crate::daemon::Daemon;

impl Spaces {
    /// Names the workspace `launch` copies by its ID: the pool keeps the
    /// start while its number may pass to another space.
    pub(super) async fn copy_by_id(&self, daemon: &dyn Daemon, launch: &mut Launch) -> Result<()> {
        let Some(SpaceChoice::Space(selector)) = &launch.copy else {
            return Ok(());
        };
        let id = self.space_id_anywhere(daemon, selector).await?;
        launch.copy = Some(SpaceChoice::Space(SpaceSelector::Id(id)));
        Ok(())
    }

    /// `blockers` as the pool keeps them, each space this machine or the
    /// hub's directory lists named by its ID, for the reason
    /// [`Self::copy_by_id`] gives. Any other stays as named, for the
    /// claimer to judge.
    pub(super) async fn blockers_by_id(
        &self,
        daemon: &dyn Daemon,
        blockers: Vec<Blocker>,
    ) -> Vec<String> {
        let mut kept = Vec::new();
        for blocker in blockers {
            let selector = match &blocker {
                Blocker::Space(named) => SpaceSelector::parse(named).ok(),
                _ => None,
            };
            let id = match selector {
                Some(selector) => self.space_id_anywhere(daemon, &selector).await.ok(),
                None => None,
            };
            kept.push(match id {
                Some(id) => SpaceSelector::id(&id).to_string(),
                None => blocker.to_string(),
            });
        }
        kept
    }
}

#[cfg(test)]
mod tests;
