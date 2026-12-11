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

    /// `blockers` as the pool keeps them, each space named by number
    /// named by its ID instead, for the reason [`Self::copy_by_id`] gives.
    /// Refused where that space is gone, which a later space may number
    /// alike. An ID stays as named, as does any other blocker.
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
