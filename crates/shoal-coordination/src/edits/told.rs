//! What each space's agent was last told its worktree's snapshots leave
//! out, so a hook tells it each path once. A daemon restart forgets it, and
//! the agent hears again once.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::edits::LeftOut;

#[derive(Default)]
pub struct ToldLeftOut(Mutex<HashMap<SpaceId, LeftOut>>);

impl ToldLeftOut {
    /// What `left_out`, the latest snapshot's, adds to what the agent of
    /// `space` was told, which it then counts as told. A path its snapshots
    /// stop leaving out counts as untold again. What was told in spaces
    /// that no longer `exist` is forgotten.
    pub fn untold(
        &self,
        space: &SpaceId,
        left_out: LeftOut,
        exists: impl Fn(&SpaceId) -> bool,
    ) -> LeftOut {
        let mut told = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        told.retain(|space, _| exists(space));
        let untold = match told.get(space) {
            Some(earlier) => left_out.since(earlier),
            None => left_out.clone(),
        };
        match left_out.is_empty() {
            true => told.remove(space),
            false => told.insert(space.clone(), left_out),
        };
        untold
    }
}

#[cfg(test)]
mod tests;
