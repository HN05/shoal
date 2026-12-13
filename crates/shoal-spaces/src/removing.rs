//! The spaces a removal has reserved. From before it removes the spaces
//! below until it deletes the space or gives up, nothing restores the
//! space's agent, opens a space below it or records a new thread it opens,
//! so the removal is not left with a space something keeps.
use crate::Spaces;
use shoal_ids::space_ids::SpaceId;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Result, ensure};

use crate::{model::Space, state::WorkspaceState};

impl Spaces {
    /// A removal holds it, or its worktree's lifecycle records one.
    pub fn being_removed(&self, space: &Space) -> bool {
        self.space_removals.reserved(&space.id)
            || space
                .worktree()
                .is_some_and(|worktree| worktree.state == WorkspaceState::Removing)
    }
}

/// Shared with the store's thread, which reads them in the transactions
/// that record what a reserved space refuses. Each reservation says
/// whether it takes the spaces below, as a removal does and a conversion
/// does not.
#[derive(Clone, Default)]
pub struct Removing(Arc<Mutex<HashMap<SpaceId, bool>>>);

impl Removing {
    /// Holds until the returned reservation drops, for a removal that takes
    /// the spaces below. Refuses a space another removal holds.
    pub fn reserve(&self, id: &SpaceId) -> Result<Reservation<'_>> {
        self.reserve_taking(id, true)
    }

    /// [`Self::reserve`] for a conversion, which takes no space below.
    pub fn reserve_converting(&self, id: &SpaceId) -> Result<Reservation<'_>> {
        self.reserve_taking(id, false)
    }

    fn reserve_taking(&self, id: &SpaceId, below: bool) -> Result<Reservation<'_>> {
        let mut reserved = self.lock();
        let std::collections::hash_map::Entry::Vacant(entry) = reserved.entry(id.to_owned()) else {
            anyhow::bail!("the space is already being removed; it will disappear shortly");
        };
        entry.insert(below);
        drop(reserved);
        Ok(Reservation {
            removing: self,
            id: id.to_owned(),
        })
    }

    pub fn reserved(&self, id: &SpaceId) -> bool {
        self.lock().contains_key(id)
    }

    /// Whether a removal that takes the spaces below holds the space.
    pub fn takes_below(&self, id: &SpaceId) -> bool {
        self.lock().get(id).copied().unwrap_or(false)
    }

    /// Refuses new work, such as a hold, a thread or a launch, while a
    /// removal holds the space, and for a workspace while its worktree is
    /// not ready. A reservation precedes the removal's next read on the
    /// store's one thread, so that read sees what this lets through.
    pub fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        ensure!(!self.reserved(id), "the space is being removed");
        crate::store::require_ready_space(db.state(), id)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<SpaceId, bool>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Reservation<'a> {
    removing: &'a Removing,
    id: SpaceId,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.removing.lock().remove(&self.id);
    }
}

#[cfg(test)]
mod tests;
