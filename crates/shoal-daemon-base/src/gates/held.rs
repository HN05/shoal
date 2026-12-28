//! The holder travels with the mutex guard, even when a different task
//! finishes the work.
use std::{
    panic::Location,
    sync::{Arc, Mutex},
};

use super::waits::Waits;
use shoal_protocol::{
    profile::{self, Activity, Kind, Source},
    running_units::UnitName,
};
use tokio::{
    sync::{Mutex as AsyncMutex, OwnedMutexGuard},
    time::Instant,
};

use crate::{log, slow_record};

#[derive(Default)]
pub struct Tracked {
    mutex: Arc<AsyncMutex<()>>,
    holder: Mutex<Option<Holder>>,
}

struct Holder {
    work: Activity,
    since: Instant,
}

#[must_use = "the gate is released at once when dropped"]
pub struct Gate {
    _guard: OwnedMutexGuard<()>,
    lock: Arc<Tracked>,
    gate: &'static str,
    since: Instant,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gate").field("gate", &self.gate).finish()
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.lock.holder.lock().unwrap().take();
        profile::step(Kind::GateHold, self.since.elapsed(), || {
            Source::Named(self.gate)
        });
    }
}

impl Tracked {
    pub(super) fn description(&self, gate: &str) -> String {
        match self.holder.lock().unwrap().as_ref() {
            Some(holder) => format!(
                "{gate} held by {} for {}",
                holder.work,
                log::elapsed(holder.since.elapsed())
            ),
            None => format!("{gate} between holders"),
        }
    }

    fn held_by(&self) -> Option<UnitName> {
        let holder = self.holder.lock().unwrap();
        holder.as_ref().map(|holder| UnitName::from(&holder.work))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn try_lock(&self) -> Result<tokio::sync::MutexGuard<'_, ()>, tokio::sync::TryLockError> {
        self.mutex.try_lock()
    }

    #[track_caller]
    pub(super) fn try_hold(self: Arc<Self>, gate: &'static str) -> Option<Gate> {
        let guard = self.mutex.clone().try_lock_owned().ok()?;
        Some(self.hold(gate, guard, Location::caller()))
    }

    pub(super) async fn wait(
        self: Arc<Self>,
        gate: &'static str,
        waits: &Waits,
        site: &'static Location<'static>,
    ) -> Gate {
        let lock = self.clone();
        let waiting = slow_record::waits_for(gate, move || lock.held_by().into_iter().collect());
        let guard = waits
            .acquire(&self, gate, site, self.mutex.clone().lock_owned())
            .await;
        drop(waiting);
        self.hold(gate, guard, site)
    }

    fn hold(
        self: Arc<Self>,
        gate: &'static str,
        guard: OwnedMutexGuard<()>,
        site: &'static Location<'static>,
    ) -> Gate {
        let since = Instant::now();
        *self.holder.lock().unwrap() = Some(Holder {
            work: Activity::current(site),
            since,
        });
        Gate {
            _guard: guard,
            lock: self,
            gate,
            since,
        }
    }
}
