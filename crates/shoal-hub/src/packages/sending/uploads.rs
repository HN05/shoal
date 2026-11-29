//! One package upload of a space at a time on this machine, so a package it
//! builds later also reaches the hub later.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use shoal_ids::space_ids::SpaceId;
use tokio::sync::OwnedMutexGuard;

/// The lock of each space whose package this machine uploaded.
#[derive(Default)]
pub(crate) struct Uploads {
    spaces: Mutex<HashMap<SpaceId, Arc<tokio::sync::Mutex<()>>>>,
}

impl Uploads {
    /// Wait until no other upload of the space `id` runs, and hold off the
    /// next one until the guard drops.
    pub(crate) async fn one_at_a_time(&self, id: &SpaceId) -> OwnedMutexGuard<()> {
        let lock = (self.spaces.lock().unwrap())
            .entry(id.clone())
            .or_default()
            .clone();
        lock.lock_owned().await
    }
}

#[cfg(test)]
mod tests;
