//! Restart a managed daemon after its installed executable is replaced.
use crate::fsutil::FileIdentity;
use std::{path::PathBuf, sync::Arc, time::Duration};

use tokio::{sync::OwnedRwLockWriteGuard, time::Instant};

use super::{
    Manager,
    exit_wait::{self, Passes},
    gates::HeldBack,
    log,
    notifications::AlertKind,
};
use crate::protocol::{Exit, Work};

/// How long a restart onto a replaced executable may wait for work in
/// progress before the user hears what holds it back. Commands of the new
/// release wait as long for it.
const PATIENCE: Duration = Duration::from_secs(10 * 60);

/// The executable a managed daemon was started from, whose replacement
/// restarts it.
pub(super) struct Executable {
    pub(super) path: PathBuf,
    original: FileIdentity,
}

impl Executable {
    /// The daemon calls this before any startup work, while the path still
    /// names the running binary, so a replacement during startup is already
    /// pending.
    fn started() -> Option<Self> {
        let path = crate::service::executable(None).ok()?;
        let original = FileIdentity::of(&path).ok()?;
        Some(Self { path, original })
    }

    /// Whether an update replaced it, so the daemon restarts onto the update
    /// once its work allows.
    pub(super) fn replaced(&self) -> bool {
        crate::fsutil::executables::is_executable(&self.path).unwrap_or(false)
            && self.original.replaced_at(&self.path)
    }
}

pub(super) struct Update {
    pub(super) executable: Arc<Executable>,
    pending: Option<Pending>,
    reported: bool,
    /// Whether the hub heard of the replacement, which a Homebrew hub
    /// rolls out.
    told_hub: bool,
}

/// A restart onto the replaced executable that waits for the work in
/// progress.
struct Pending {
    /// When this daemon found its executable replaced.
    found: Instant,
    /// New work held back so that the work in progress can end, until
    /// requests and background passes alone have run so long that they may
    /// have hung, as an exit that waits stops waiting for them.
    held_back: Option<HeldBack>,
    passes: Passes,
}

impl Pending {
    /// Hold new work back for the restart onto the executable an update
    /// replaced just now.
    fn hold_back(manager: &Manager) -> Self {
        log!("daemon executable was updated; holding back new work until the restart");
        Self {
            found: Instant::now(),
            held_back: Some(manager.gates.hold_back(Exit::Restart)),
            passes: Passes::default(),
        }
    }

    /// Let new work start again once `running` shows that requests or
    /// background passes may have hung, so they never hold it back for good.
    fn release_hung(&mut self, running: &[Work], now: Instant) {
        if self.passes.hung(running, now) && self.held_back.take().is_some() {
            log!("requests or background passes may hang; new work starts again until the restart");
        }
    }
}

impl Update {
    /// Record the executable this daemon was started from.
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

    /// Operations held off for a restart onto the replaced executable, once
    /// nothing the restart would cut off runs. From the replacement on, new
    /// work waits for the next daemon, as during any restart, so work that
    /// keeps starting never holds the restart back. While work in progress
    /// holds it back past [`PATIENCE`], the user hears once what that work
    /// is.
    pub(super) async fn quiesce(&mut self, manager: &Manager) -> Option<OwnedRwLockWriteGuard<()>> {
        if !self.executable.replaced() {
            self.pending = None;
            self.told_hub = false;
            return None;
        }
        if !self.told_hub {
            self.told_hub = true;
            manager.hub.executable_replaced(manager).await;
        }
        // A rollout's stage holds every machine's restart until its switch.
        if manager.hub.holds_restart(manager) {
            self.pending = None;
            return None;
        }
        let pending = self
            .pending
            .get_or_insert_with(|| Pending::hold_back(manager));
        if let Some(quiescence) = exit_wait::quiesce(manager).await {
            return Some(quiescence);
        }
        let running = manager.work_an_exit_cuts_off().await;
        let now = Instant::now();
        if let Ok(running) = &running {
            pending.release_hung(running, now);
        }
        if report_due(pending.found, self.reported, now) {
            self.reported = true;
            report_held_back(manager, running, pending.held_back.is_some()).await;
        }
        None
    }
}

/// Whether a restart that has waited since `found` has waited long enough
/// to tell the user, unless it `reported` already.
fn report_due(found: Instant, reported: bool, now: Instant) -> bool {
    !reported && now.duration_since(found) >= PATIENCE
}

/// Tell the user, and the daemon's log, what holds back its restart onto
/// the replaced executable: the `running` work, and whether it still
/// `holds` new work back.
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

/// What the user reads while `work` holds back the restart, which `holds`
/// new work back unless requests or background passes may have hung.
fn held_back(work: &[Work], holds: bool) -> String {
    let waits = match holds {
        true => "new work waits for the restart, and ",
        false => "",
    };
    format!(
        "An update replaced Shoal's executable {} minutes ago, and the daemon still runs the old one: it restarts once {} no longer runs. Until then {waits}the daemon cannot start workers, such as terminals; `shoal daemon restart --force` restarts it now and cuts that work off",
        PATIENCE.as_secs() / 60,
        Work::names(work),
    )
}

#[cfg(test)]
mod tests;
