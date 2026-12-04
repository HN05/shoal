//! Restart a managed daemon after its installed executable is replaced.
use crate::fsutil::FileIdentity;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::OwnedRwLockWriteGuard;

use super::{Manager, exit_wait, log, notifications::AlertKind};
use crate::protocol::Work;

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
    /// When this daemon first found its executable replaced.
    found: Option<Instant>,
    reported: bool,
}

impl Update {
    /// Record the executable this daemon was started from.
    pub(super) fn new(managed: bool) -> Option<Self> {
        if !managed {
            return None;
        }
        Some(Self {
            executable: Arc::new(Executable::started()?),
            found: None,
            reported: false,
        })
    }

    /// Operations held off for a restart onto the replaced executable, once
    /// nothing the restart would cut off runs. While work holds it back
    /// past [`PATIENCE`], the user hears once what that work is.
    pub(super) async fn quiesce(&mut self, manager: &Manager) -> Option<OwnedRwLockWriteGuard<()>> {
        if !self.executable.replaced() {
            return None;
        }
        if let Some(quiescence) = exit_wait::quiesce(manager).await {
            return Some(quiescence);
        }
        let now = Instant::now();
        let found = *self.found.get_or_insert(now);
        if report_due(found, self.reported, now) {
            self.reported = true;
            report_held_back(manager).await;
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
/// the replaced executable.
async fn report_held_back(manager: &Manager) {
    let work = match manager.work_an_exit_cuts_off().await {
        Ok(work) => work,
        Err(error) => {
            log!("work holding back the update not read: {error:#}");
            vec![Work::Other]
        }
    };
    let message = held_back(&work);
    log!("{message}");
    (manager.coordination)
        .notify(manager, None, AlertKind::EnvironmentProblem, message)
        .await;
}

/// What the user reads while `work` holds back the restart.
fn held_back(work: &[Work]) -> String {
    format!(
        "An update replaced Shoal's executable {} minutes ago, and the daemon still runs the old one: it restarts once {} no longer runs. Until then it cannot start workers, such as terminals; `shoal daemon restart --force` restarts it now and cuts that work off",
        PATIENCE.as_secs() / 60,
        Work::names(work),
    )
}

#[cfg(test)]
mod tests;
