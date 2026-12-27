use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::absorb::MovedAccess;
use shoal_protocol::target_checks::lifecycle::{absorb_done, reservable};
use shoal_store::{State, Write};

use super::parties::Parties;
use crate::Spaces;
use crate::accesses::records::{self, StoredAccess};
use crate::model::{Access, Space, SpaceRef, WorktreeHold};
use crate::removing::Removing;
use crate::tree::{
    move_up::{ensure_movable, move_up},
    reserved_by_removal,
};

pub(super) struct Transferred {
    pub(super) worktrees: Vec<MovedAccess>,
    pub(super) children: Vec<SpaceRef>,
}

impl Spaces {
    /// Refuses what [`Self::transfer`] would, before the absorb stops anything.
    pub(super) fn check_transfer(
        &self,
        target: &Space,
        into: &SpaceId,
        forced: bool,
    ) -> Result<()> {
        let removals = [self.space_removals.clone(), self.completed_owners.clone()];
        ensure_transferable(&self.store.state(), (target, into), forced, &removals)
    }

    /// Moves what the absorbed space's removal would otherwise take, all or
    /// nothing.
    pub(super) async fn transfer(&self, parties: &Parties) -> Result<Transferred> {
        let removals = [self.space_removals.clone(), self.completed_owners.clone()];
        let (target, into) = (parties.target.clone(), parties.into.id.clone());
        let forced = parties.forced;
        (self.store)
            .write(move |tx| {
                ensure_transferable(&tx.state(), (&target, &into), forced, &removals)?;
                Ok(Transferred {
                    worktrees: give_accesses(tx, &target.id, &into),
                    children: lift_children(tx, &target.id, &removals)?,
                })
            })
            .await
    }
}

fn ensure_transferable(
    state: &State,
    (target, into): (&Space, &SpaceId),
    forced: bool,
    removals: &[Removing; 2],
) -> Result<()> {
    let done = crate::spaces::done::recorded(state, &target.id).is_some();
    absorb_done(target, done, forced)?;
    ensure_staying(state, [&target.id, into], removals)?;
    ensure_worktrees_free(state, &target.id)?;
    for child in shoal_store::tree::children(state, &target.id) {
        ensure_movable(state, &child, removals)?;
    }
    Ok(())
}

fn ensure_worktrees_free(state: &State, id: &SpaceId) -> Result<()> {
    for given in records::of(state, id) {
        if let Some(row) = shoal_store::spaces::worktree_row(state, &given.worktree.id) {
            ensure!(
                reservable(row.state, false),
                "{} is {}; try again once that ends",
                given.worktree.label(),
                row.state
            );
        }
    }
    Ok(())
}

fn ensure_staying(state: &State, spaces: [&SpaceId; 2], removals: &[Removing; 2]) -> Result<()> {
    for id in spaces {
        ensure!(
            shoal_store::spaces::exists(state, id),
            "space {id} was removed meanwhile"
        );
    }
    ensure!(
        !reserved_by_removal(removals, spaces.into_iter()),
        "a removal holds one of the spaces; try again once it ends"
    );
    Ok(())
}

/// The absorbed space's own accesses end with its removal, so each worktree
/// has a space that keeps it throughout.
fn give_accesses(tx: &Write<'_>, from: &SpaceId, to: &SpaceId) -> Vec<MovedAccess> {
    let state = tx.state();
    let mut moved = Vec::new();
    for given in records::of(&state, from) {
        let id = &given.worktree.id;
        let own = (records::stored_of(&state, id).into_iter())
            .find(|own| own.space_id == *to)
            .map(|StoredAccess { access, hold, .. }| (access, hold));
        let (access, hold) = joined(own, (given.access, given.hold));
        records::grant(tx, to, id, access, hold.clone());
        moved.push(MovedAccess {
            worktree: given.worktree,
            access,
            hold,
        });
    }
    moved
}

type Standing = (Access, Option<WorktreeHold>);

/// The wider access, held when either space held the worktree.
fn joined(own: Option<Standing>, given: Standing) -> Standing {
    let Some((own_access, own_hold)) = own else {
        return given;
    };
    let access = match (own_access, given.0) {
        (Access::Read, Access::Read) => Access::Read,
        (Access::Write, _) | (_, Access::Write) => Access::Write,
    };
    (access, own_hold.or(given.1))
}

fn lift_children(tx: &Write<'_>, id: &SpaceId, removals: &[Removing; 2]) -> Result<Vec<SpaceRef>> {
    let children = crate::tree::children(&tx.read(), id)?;
    for child in &children {
        move_up(tx, &child.id, removals)?;
    }
    Ok(children)
}

#[cfg(test)]
mod tests;
