//! Moving a space, with the spaces below it, below another space or to the
//! top level, as `shoal reparent` asks. See `docs/design/spaces.md`.
mod decide;

use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension as _};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::Write;

use super::Parent;
use crate::{model::Reparented, model::SpaceRef, removing::Removing};
use decide::{Change, Hold, Placement};

impl Spaces {
    /// Moves the space `id`, with the spaces below it, below the space
    /// `parent`, or to the top level for space 0. A parent here takes it as
    /// [`super::ensure_parent`] says, and one another joined machine runs as
    /// the hub lists it.
    pub async fn reparent(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        parent: &SpaceId,
    ) -> Result<Reparented> {
        let wanted = parent.clone().unless_root();
        if let Some(parent) = &wanted
            && self.find_space(parent).await?.is_none()
        {
            self.ensure_parent_elsewhere_takes(daemon, id, parent)
                .await?;
        }
        let wanted = self.parent_link(daemon, wanted).await?;
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        let moving = id.clone();
        (self.store)
            .write(move |tx| reparent(tx, &moving, wanted.as_ref(), &held))
            .await
    }

    /// Refuses the space `parent`, which another joined machine runs, as
    /// the parent of the space `id`, as its machine last reported it.
    async fn ensure_parent_elsewhere_takes(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        parent: &SpaceId,
    ) -> Result<()> {
        let held = id.clone();
        let repository = (self.store)
            .read(move |db| repository_of(db, &held))
            .await?;
        daemon
            .hub()
            .ensure_parent_elsewhere(Some(id), repository.as_ref(), parent)
            .await
    }
}

/// Records `wanted`, none for the top level, as the parent of the space
/// `id`, unless it is its parent already.
fn reparent(
    tx: &Write<'_>,
    id: &SpaceId,
    wanted: Option<&Parent>,
    held: &[Removing; 2],
) -> Result<Reparented> {
    ensure_moves_out_of_no_machine_work(tx, id)?;
    let placement = placement(tx, id, wanted.map(|parent| &parent.id), held)?;
    let from = shoal_store::parent_records::named_parent(tx, id)?;
    let change = decide::decide(&placement)?;
    if change == Change::Reparent {
        match wanted {
            Some(parent) => super::place_below(tx, repository_of(tx, id)?.as_ref(), id, parent)?,
            None => super::set_parent(tx, id, None)?,
        }
    }
    Ok(Reparented {
        space: shoal_store::tree::space_ref_of(tx, id)?
            .ok_or_else(|| anyhow::anyhow!("space {id} no longer exists"))?,
        from: from.or_else(|| placement.current.map(named_by_id)),
        to: shoal_store::parent_records::named_parent(tx, id)?,
        changed: change == Change::Reparent,
    })
}

/// What [`decide::decide`] reads of the space `id` and the parents it
/// leaves and goes below.
fn placement(
    db: &Connection,
    id: &SpaceId,
    wanted: Option<&SpaceId>,
    held: &[Removing; 2],
) -> Result<Placement> {
    let current = super::parent_id(db, id)?;
    let involved = [Some(id), current.as_ref(), wanted];
    let mut holds = Vec::new();
    if super::reserved_by_removal(held, involved.into_iter().flatten()) {
        holds.push(Hold::Removal);
    }
    for space in involved.into_iter().flatten() {
        if shoal_store::space_moving(db, space)? {
            holds.push(Hold::Move);
        }
    }
    Ok(Placement {
        current,
        wanted: wanted.cloned(),
        holds,
    })
}

/// The machine's own work stays below the system space, so none of it
/// escapes its restrictions.
fn ensure_moves_out_of_no_machine_work(db: &Connection, id: &SpaceId) -> Result<()> {
    let above = shoal_store::tree::ancestors(db, id)?;
    ensure!(
        !above.iter().any(|space| space.id.is_system()),
        "the space is the machine's own work, which stays below the system space"
    );
    Ok(())
}

fn repository_of(db: &Connection, id: &SpaceId) -> Result<Option<RepositoryId>> {
    Ok(db
        .query_row(
            "SELECT repository_id FROM spaces WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// A parent this machine knows nothing more of than its ID.
fn named_by_id(id: SpaceId) -> SpaceRef {
    SpaceRef {
        name: id.to_string().into(),
        id,
        worktree: None,
    }
}

#[cfg(test)]
mod tests;
