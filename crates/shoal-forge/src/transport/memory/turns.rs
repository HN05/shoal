use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

#[derive(Clone, Default)]
pub struct Turns(Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>);

pub struct Turn {
    turns: Turns,
    key: String,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl Turns {
    pub async fn take(&self, key: String) -> Turn {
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
    fn drop(&mut self) {
        let mut locks = self.turns.locks();
        if locks
            .get(&self.key)
            // Only the map and this turn refer to a lock no other turn holds or awaits.
            .is_some_and(|lock| Arc::strong_count(lock) == 2)
        {
            locks.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests;
