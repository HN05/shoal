//! Moving a space up one level: below the space above its parent, or to the
//! top level where that space cannot take it, as when its parent goes but
//! it stays.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::daemon::Restack;

use crate::{model::SpaceRef, removing::Removing};

impl Spaces {
    /// Returns the space it is below now. A workspace whose branch builds on
    /// the workspace `restack` names is then stacked past it as `restack`
    /// says.
    pub async fn move_up_one_level(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        restack: Option<&Restack<'_>>,
    ) -> Result<SpaceRef> {
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        let moving = id.clone();
        let above = (self.store)
            .write(move |tx| move_up(tx, &moving, &held))
            .await?;
        if let Some(restack) = restack
            && let Some(stacked) =
                (restack.base.stacked_workspaces.iter()).find(|stacked| stacked.id == *id)
        {
            daemon.pull_requests().restack(stacked, restack).await?;
        }
        Ok(above)
    }
}

/// Refuses while a removal `held` reserves the space or either parent: a
/// removal that listed the spaces below one of them would otherwise miss
/// it.
fn move_up(tx: &Write<'_>, id: &SpaceId, held: &[Removing; 2]) -> Result<SpaceRef> {
    let state = tx.state();
    let parent = super::parent_id(&state, id)?;
    ensure!(!parent.is_root(), "the space is already at the top level");
    let above =
        shoal_store::parent_records::link(&state, &parent).map(|link| link.parent_id.clone());
    let involved = [Some(id), Some(&parent), above.as_ref()];
    ensure!(
        !super::reserved_by_removal(held, involved.into_iter().flatten()),
        "a removal holds the space or the spaces above it; try again once it ends"
    );
    let state = tx.state();
    let repository = shoal_store::spaces::repository_of(&state, id);
    let takes =
        |above: &&SpaceId| super::ensure_parent(&state, repository.as_ref(), id, above).is_ok();
    let above = above
        .as_ref()
        .filter(takes)
        .cloned()
        .map_or_else(super::Parent::root, super::Parent::by_id);
    super::set_parent(tx, id, &above)?;
    super::parent(&tx.read(), id)?.ok_or_else(|| anyhow::anyhow!("parent {} disappeared", above.id))
}

#[cfg(test)]
mod tests;
