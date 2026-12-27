use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{State, Write};

use crate::{model::SpaceRef, removing::Removing};

/// The space above the parent of `id`, once `id` may move there. A removal that
/// listed the spaces below one of them would otherwise miss it.
pub(crate) fn ensure_movable(
    state: &State,
    id: &SpaceId,
    held: &[Removing; 2],
) -> Result<Option<SpaceId>> {
    let parent = super::parent_id(state, id)?;
    ensure!(!parent.is_root(), "the space is already at the top level");
    let above =
        shoal_store::parent_records::link(state, &parent).map(|link| link.parent_id.clone());
    let involved = [Some(id), Some(&parent), above.as_ref()];
    ensure!(
        !super::reserved_by_removal(held, involved.into_iter().flatten()),
        "a removal holds the space or the spaces above it; try again once it ends"
    );
    Ok(above)
}

pub(crate) fn move_up(tx: &Write<'_>, id: &SpaceId, held: &[Removing; 2]) -> Result<SpaceRef> {
    let state = tx.state();
    let above = ensure_movable(&state, id, held)?;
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
