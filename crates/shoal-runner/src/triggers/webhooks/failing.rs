//! The kept webhook deliveries whose firing failed, with when it first
//! failed. A restart forgets them, which gives each another day.
use std::{
    collections::{HashMap, HashSet},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use crate::time::UnixTime;

/// A delivery whose firing keeps failing this long is given up.
pub(super) const GIVEN_UP_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Default)]
pub(crate) struct FailingDeliveries(Mutex<HashMap<i64, UnixTime>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failed {
    Retried,
    GivenUp,
}

impl FailingDeliveries {
    pub(super) fn failed(&self, id: i64, now: UnixTime) -> Failed {
        let mut failing = self.lock();
        let since = *failing.entry(id).or_insert(now);
        if since + GIVEN_UP_AFTER > now {
            return Failed::Retried;
        }
        failing.remove(&id);
        Failed::GivenUp
    }

    pub(super) fn fired(&self, id: i64) {
        self.lock().remove(&id);
    }

    pub(super) fn keep(&self, kept: &HashSet<i64>) {
        self.lock().retain(|id, _| kept.contains(id));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, UnixTime>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
