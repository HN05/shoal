//! The turns an account's work takes on one key, such as its review
//! submissions to one PR.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// The lock of each key a turn holds or awaits; clones share them.
#[derive(Clone, Default)]
pub(crate) struct Turns(Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>);

/// A turn on a key, which ends when it drops.
pub(crate) struct Turn {
    turns: Turns,
    key: String,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl Turns {
    /// Wait for the turn on `key`.
    pub(crate) async fn take(&self, key: String) -> Turn {
        let lock = self.locks().entry(key.clone()).or_default().clone();
        Turn {
            turns: self.clone(),
            key,
            _held: lock.lock_owned().await,
        }
    }

    fn locks(&self) -> MutexGuard<'_, HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Turn {
    /// Forget the key's lock once no other turn holds or awaits it: then
    /// only the map and this turn refer to it.
    fn drop(&mut self) {
        let mut locks = self.turns.locks();
        if locks
            .get(&self.key)
            .is_some_and(|lock| Arc::strong_count(lock) == 2)
        {
            locks.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests;
