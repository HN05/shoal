//! What forge responses taught, kept per account the daemon acts as.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use shoal_forge::transport::memory::{Memory, Turns};

#[derive(Default)]
pub(super) struct ForgeMemories {
    memories: Mutex<HashMap<String, Memory>>,
    /// Every account's: accounts the config tells apart may act as one
    /// forge user, whose GitLab drafts any of their reviews publishes.
    turns: Turns,
}

impl ForgeMemories {
    /// The memory of forge responses to the account `identity` names.
    pub(super) fn of(&self, identity: &str) -> Memory {
        let mut memories = (self.memories.lock()).unwrap_or_else(PoisonError::into_inner);
        let memory = memories.entry(identity.to_owned());
        memory
            .or_insert_with(|| Memory::taking(self.turns.clone()))
            .clone()
    }
}

#[cfg(test)]
mod tests;
