//! From before a removal removes the spaces below until it deletes the space or
//! gives up, nothing restores the space's agent, opens a space below it or
//! records a new thread it opens, so the removal is not left with a space
//! something keeps.
use crate::Spaces;
use shoal_ids::space_ids::SpaceId;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Result, ensure};

use crate::{model::Space, state::WorkspaceState};

impl Spaces {
    pub fn being_removed(&self, space: &Space) -> bool {
        self.space_removals.reserved(&space.id)
            || space
                .worktree()
                .is_some_and(|worktree| worktree.state == WorkspaceState::Removing)
    }
}

/// Shared with the store's thread, which reads them in the transactions that
/// record what a reserved space refuses. Each reservation says whether it takes
/// the spaces below, as a removal does and a conversion does not.
#[derive(Clone, Default)]
pub struct Removing(Arc<Reservations>);

pub(crate) fn already_removing() -> anyhow::Error {
    anyhow::anyhow!("the space is already being removed; it will disappear shortly")
}

#[derive(Default)]
struct Reservations {
    held: Mutex<HashMap<SpaceId, bool>>,
    ended: tokio::sync::Notify,
}

impl Removing {
    pub fn reserve(&self, id: &SpaceId) -> Result<Reservation> {
        self.reserve_taking(id, true)
    }

    pub fn reserve_converting(&self, id: &SpaceId) -> Result<Reservation> {
        self.reserve_taking(id, false)
    }

    fn reserve_taking(&self, id: &SpaceId, below: bool) -> Result<Reservation> {
        let mut reserved = self.lock();
        let std::collections::hash_map::Entry::Vacant(entry) = reserved.entry(id.to_owned()) else {
            return Err(already_removing());
        };
        entry.insert(below);
        drop(reserved);
        Ok(Reservation {
            removing: self.clone(),
            id: id.to_owned(),
        })
    }

    pub fn reserved(&self, id: &SpaceId) -> bool {
        self.lock().contains_key(id)
    }

    /// Whether a removal, rather than a conversion, reserves the space.
    pub fn removes(&self, id: &SpaceId) -> bool {
        self.lock().get(id).copied().unwrap_or(false)
    }

    /// Returns once no removal reserves the space, as once it deleted the space
    /// or gave up.
    pub async fn settled(&self, id: &SpaceId) {
        loop {
            let ended = self.0.ended.notified();
            tokio::pin!(ended);
            ended.as_mut().enable();
            if !self.removes(id) {
                return;
            }
            ended.await;
        }
    }

    /// A reservation precedes the removal's next read on the store's one
    /// thread, so that read sees what this lets through.
    pub fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        ensure!(!self.reserved(id), "the space is being removed");
        crate::store::require_ready_space(db.state(), id)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<SpaceId, bool>> {
        self.0.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Reservation {
    removing: Removing,
    id: SpaceId,
}

impl Reservation {
    pub fn space(&self) -> &SpaceId {
        &self.id
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.removing.lock().remove(&self.id);
        self.removing.0.ended.notify_waiters();
    }
}

#[cfg(test)]
mod tests;
