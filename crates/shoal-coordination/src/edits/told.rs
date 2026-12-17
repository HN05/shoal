use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::edits::LeftOut;

/// A daemon restart forgets what each agent was told, so the agent hears
/// each path again once.
#[derive(Default)]
pub struct ToldLeftOut(Mutex<HashMap<SpaceId, LeftOut>>);

impl ToldLeftOut {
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
