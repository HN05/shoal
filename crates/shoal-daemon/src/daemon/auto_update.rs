use crate::fsutil::FileIdentity;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{sync::OwnedRwLockWriteGuard, time::Instant};

use super::{
    Manager,
    exit_wait::{self, Passes},
    gates::HeldBack,
    log,
    notifications::AlertKind,
};
use crate::protocol::{Exit, Work};

/// Commands of the new release wait as long for the restart.
const RESTART_REPORTED_AFTER: Duration = Duration::from_secs(10 * 60);

pub(super) const FORCE: &str =
    "`shoal daemon restart --force` restarts it now and cuts that work off";

pub(super) struct Executable {
    pub(super) path: PathBuf,
    original: FileIdentity,
    blocking: Mutex<Vec<Work>>,
}

impl Executable {
    fn started() -> Option<Self> {
        Some(Self {
            path: crate::service::executable(None).ok()?,
            original: crate::installed::started().identity()?,
            blocking: Mutex::default(),
        })
    }

    pub(super) fn replaced(&self) -> bool {
        crate::fsutil::executables::is_executable(&self.path).unwrap_or(false)
            && self.original.replaced_at(&self.path)
    }

    pub(super) fn restart(&self, manager: &Manager) -> Restart {
        if !self.replaced() {
            Restart::Unneeded
        } else if manager.hub.holds_restart(manager) {
            Restart::AtRolloutSwitch
        } else {
            Restart::OnceWorkAllows(self.blocking().clone())
        }
    }

    fn blocking(&self) -> MutexGuard<'_, Vec<Work>> {
        self.blocking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn blocked_by(&self, work: &[Work]) {
        work.clone_into(&mut self.blocking());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Restart {
    Unneeded,
    OnceWorkAllows(Vec<Work>),
    AtRolloutSwitch,
}

pub(super) struct Update {
    pub(super) executable: Arc<Executable>,
    pending: Option<Pending>,
    reported: bool,
    told_hub: bool,
}

struct Pending {
    found: Instant,
    held_back: Option<HeldBack>,
    passes: Passes,
}

impl Pending {
    fn hold_back(manager: &Manager) -> Self {
        log!("daemon executable was updated; holding back new work until the restart");
        Self {
            found: Instant::now(),
            held_back: Some(manager.gates.hold_back(Exit::Restart)),
            passes: Passes::default(),
        }
    }

    /// Requests or background passes that run this long may have hung, so they
    /// never hold new work back for good.
    fn release_hung(&mut self, running: &[Work], now: Instant) {
        if self.passes.hung(running, now) && self.held_back.take().is_some() {
            log!("requests or background passes may hang; new work starts again until the restart");
        }
    }
}

impl Update {
    pub(super) fn new(managed: bool) -> Option<Self> {
        if !managed {
            return None;
        }
        Some(Self {
            executable: Arc::new(Executable::started()?),
            pending: None,
            reported: false,
            told_hub: false,
        })
    }

    pub(super) async fn quiesce(&mut self, manager: &Manager) -> Option<OwnedRwLockWriteGuard<()>> {
        if !self.told_hub && self.executable.replaced() {
            self.told_hub = true;
            manager.hub.executable_replaced(manager).await;
        }
        match self.executable.restart(manager) {
            Restart::Unneeded => {
                self.pending = None;
                self.told_hub = false;
                None
            }
            Restart::AtRolloutSwitch => {
                self.pending = None;
                None
            }
            Restart::OnceWorkAllows(_) => self.quiesce_work(manager).await,
        }
    }

    /// From the replacement on, new work waits for the next daemon, so work
    /// that keeps starting never holds the restart back.
    async fn quiesce_work(&mut self, manager: &Manager) -> Option<OwnedRwLockWriteGuard<()>> {
        let pending = self
            .pending
            .get_or_insert_with(|| Pending::hold_back(manager));
        if let Some(quiescence) = exit_wait::quiesce(manager).await {
            return Some(quiescence);
        }
        let running = manager.work_an_exit_cuts_off().await;
        let now = Instant::now();
        if let Ok(running) = &running {
            self.executable.blocked_by(running);
            pending.release_hung(running, now);
        }
        if report_due(pending.found, self.reported, now) {
            self.reported = true;
            report_held_back(manager, running, pending.held_back.is_some()).await;
        }
        None
    }
}

fn report_due(found: Instant, reported: bool, now: Instant) -> bool {
    !reported && now.duration_since(found) >= RESTART_REPORTED_AFTER
}

async fn report_held_back(manager: &Manager, running: anyhow::Result<Vec<Work>>, holds: bool) {
    let work = match running {
        Ok(work) => work,
        Err(error) => {
            log!("work holding back the update not read: {error:#}");
            vec![Work::Other]
        }
    };
    let message = held_back(&work, holds);
    log!("{message}");
    (manager.coordination)
        .notify(manager, None, AlertKind::EnvironmentProblem, message)
        .await;
}

fn held_back(work: &[Work], holds: bool) -> String {
    let waits = match holds {
        true => "new work waits for the restart, and ",
        false => "",
    };
    format!(
        "An update replaced Shoal's executable {} minutes ago, and the daemon still runs the old one: it restarts once this work ends: {}. Until then {waits}the daemon may fail to start workers, such as terminals; {FORCE}",
        RESTART_REPORTED_AFTER.as_secs() / 60,
        Work::names(work),
    )
}

#[cfg(test)]
mod tests;
