//! What the current unit waits for, so that a wait names its holder.
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::Activity;
use crate::running_units::{UnitName, UnitWait};
use crate::time::UnixTime;

/// A unit's waits now. Clones share them.
#[derive(Clone, Default)]
pub struct UnitWaits(Arc<Mutex<Waits>>);

#[derive(Default)]
struct Waits {
    next: u64,
    oldest_first: Vec<(u64, Wait)>,
}

#[derive(Clone)]
struct Wait {
    since: UnixTime,
    gate: &'static str,
    held_by: Arc<dyn Fn() -> Vec<UnitName> + Send + Sync>,
}

/// Shows the current unit as waiting until it drops.
#[must_use = "the unit no longer shows the wait once this drops"]
pub struct Waiting {
    unit: UnitWaits,
    id: u64,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.unit
            .waits()
            .oldest_first
            .retain(|(id, _)| *id != self.id);
    }
}

/// Show the current unit as waiting for `gate`, which the work that `held_by`
/// names holds whenever the wait is read. None outside a unit.
pub fn waits_for(
    gate: &'static str,
    held_by: impl Fn() -> Vec<UnitName> + Send + Sync + 'static,
) -> Option<Waiting> {
    let unit = Activity::of_unit()?.waits;
    let wait = Wait {
        since: UnixTime::now(),
        gate,
        held_by: Arc::new(held_by),
    };
    let id = unit.waits().add(wait);
    Some(Waiting { unit, id })
}

/// What the current unit waits for, with what holds it.
pub fn current_wait() -> Option<UnitWait> {
    Activity::of_unit()?.waits.oldest()
}

impl Waits {
    fn add(&mut self, wait: Wait) -> u64 {
        self.next += 1;
        self.oldest_first.push((self.next, wait));
        self.next
    }
}

impl UnitWaits {
    fn waits(&self) -> MutexGuard<'_, Waits> {
        // Each change is complete before the lock goes.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn oldest(&self) -> Option<UnitWait> {
        let (_, wait) = self.waits().oldest_first.first()?.clone();
        Some(UnitWait {
            since: wait.since,
            gate: wait.gate.to_owned(),
            held_by: (wait.held_by)(),
        })
    }

    /// Whether these are the waits of the unit that asks.
    pub fn are_current(&self) -> bool {
        Activity::of_unit().is_some_and(|current| Arc::ptr_eq(&current.waits.0, &self.0))
    }
}
