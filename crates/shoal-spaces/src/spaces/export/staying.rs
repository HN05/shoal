//! A move to a joined machine leaves the spaces it does not carry below the
//! spaces they were below, which then run on that machine under the same IDs.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_store::{Read, State, Write, operation_kinds};

use crate::space_operations::SpaceOperations;
use crate::state::SpaceOperationKind;

use crate::{
    model::{Space, SpaceRef},
    removing::Removing,
    state::WorkspaceState,
    tree::Parent,
};
use shoal_ids::space_ids::SpaceId;
use std::collections::{HashMap, HashSet};

pub(crate) mod moved;

impl Spaces {
    pub(super) async fn leave_behind(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        carried: &[Space],
    ) -> Result<()> {
        let leaving = leaving(space, carried);
        let id = space.id.clone();
        let moving = leaving.clone();
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        (self.store)
            .write(move |tx| move_up(tx, &moving, &id, &held))
            .await?;
        daemon
            .coordination()
            .pass_on_from(daemon.coordination_daemon(), &leaving)
            .await
    }

    pub async fn detach_behind(&self, space: &Space, carried: &[Space]) -> Result<()> {
        let leaving = leaving(space, carried);
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        (self.store)
            .write(move |tx| detach(tx, &leaving, &held))
            .await
    }

    /// The removal that ended the space here linked them already.
    pub(super) async fn attach_behind(&self, space: &Space, carried: &[Space]) {
        let leaving = leaving(space, carried);
        let attached = (self.store).write(move |tx| attach(tx, &leaving));
        if let Err(error) = attached.await {
            crate::log!("link the spaces a move left here again: {error:#}");
        }
    }

    pub async fn attach_settled_behind(&self, daemon: &dyn Daemon) -> Result<()> {
        let mut parents = HashMap::new();
        for (_, parent) in self.store.read(settled).await? {
            let link = self.parent_link(daemon, parent.clone()).await?;
            parents.insert(parent, link);
        }
        (self.store)
            .write(move |tx| attach_settled(tx, &parents))
            .await
    }
}

fn leaving(space: &Space, carried: &[Space]) -> Vec<SpaceId> {
    std::iter::once(space)
        .chain(carried)
        .map(|space| space.id.clone())
        .collect()
}

fn move_up(tx: &Write<'_>, leaving: &[SpaceId], id: &SpaceId, held: &[Removing; 2]) -> Result<()> {
    let state = tx.state();
    let above = crate::tree::parent_id(&state, id)?;
    for (space, _) in staying(&tx.read(), leaving, Some(&above), held)? {
        let repository = shoal_store::spaces::repository_of(&state, &space.id);
        let parent =
            if crate::tree::ensure_parent(&state, repository.as_ref(), &space.id, &above).is_ok() {
                Parent::by_id(above.clone())
            } else {
                Parent::root()
            };
        crate::tree::set_parent(tx, &space.id, &parent)?;
    }
    Ok(())
}

fn detach(tx: &Write<'_>, leaving: &[SpaceId], held: &[Removing; 2]) -> Result<()> {
    for (space, parent) in staying(&tx.read(), leaving, None, held)? {
        crate::tree::set_parent(tx, &space.id, &Parent::root())?;
        moved::record(tx, &space.id, &parent);
    }
    Ok(())
}

fn attach(tx: &Write<'_>, leaving: &[SpaceId]) -> Result<()> {
    for parent in leaving {
        for space in left_below(&tx.state(), parent) {
            relink(tx, &space, &Parent::by_id(parent.clone()))?;
        }
    }
    Ok(())
}

fn settled(db: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>> {
    let moves = operation_kinds::of_kind::<SpaceOperations>(db.state(), SpaceOperationKind::Move);
    let moving: HashSet<SpaceId> = (moves.into_iter())
        .map(|operation| operation.subject.clone())
        .collect();
    let left = moved::all(db.state()).into_iter();
    Ok(left
        .filter(|(_, parent)| !moving.contains(parent))
        .collect())
}

fn attach_settled(tx: &Write<'_>, parents: &HashMap<SpaceId, Parent>) -> Result<()> {
    for (space, parent) in settled(&tx.read())? {
        let parent = (parents.get(&parent).cloned()).unwrap_or_else(|| Parent::by_id(parent));
        relink(tx, &space, &parent)?;
    }
    Ok(())
}

pub(crate) fn left_below(state: &State, parent: &SpaceId) -> Vec<SpaceId> {
    moved::below(state, parent)
}

fn relink(tx: &Write<'_>, space: &SpaceId, parent: &Parent) -> Result<()> {
    crate::tree::set_parent(tx, space, parent)?;
    moved::forget(tx, space);
    Ok(())
}

/// A removal that listed the spaces below one of those would otherwise miss it.
fn staying(
    tx: &Read<'_>,
    leaving: &[SpaceId],
    above: Option<&SpaceId>,
    held: &[Removing; 2],
) -> Result<Vec<(SpaceRef, SpaceId)>> {
    let reserved = |id: &SpaceId| held.iter().any(|removing| removing.reserved(id));
    let mut staying = Vec::new();
    for id in leaving {
        let children = crate::tree::children(tx, id)?;
        let stays = (children.into_iter()).filter(|child| !leaving.contains(&child.id));
        staying.extend(stays.map(|child| (child, id.clone())));
    }
    let involved = (leaving.iter())
        .chain(above)
        .chain(staying.iter().map(|(space, _)| &space.id));
    for id in involved {
        ensure!(
            !reserved(id)
                && !crate::store::lifecycle::in_state(tx.state(), id, WorkspaceState::Removing),
            "a removal holds the spaces it would leave here; export it once that ends"
        );
    }
    Ok(staying)
}
