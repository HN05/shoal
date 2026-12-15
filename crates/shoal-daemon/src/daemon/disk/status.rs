use super::{Disk, Filesystem, Manager};
use crate::daemon::notifications::{About, AlertKind};
use crate::model::{DiskProblem, DiskStatus};
use shoal_daemon_base::alerts::NewAlert;
use std::path::Path;

pub(super) fn publish(
    manager: &Manager,
    settings: &Disk,
    path: &Path,
    free_bytes: Option<u64>,
    problem: DiskProblem,
    cleanup_exhausted: bool,
) {
    let status = DiskStatus {
        machine: shoal_core::process::machine::hostname(),
        path: path.display().to_string(),
        problem,
        free_bytes,
        reopen_bytes: settings.cleanup_free_bytes(),
        cleanup_exhausted,
    };
    manager.disk_status.send_replace(Some(status));
}

#[derive(Default)]
pub(super) struct Alerts {
    delivered: Option<(DiskProblem, String, bool)>,
}

impl Alerts {
    pub(super) async fn update(
        &mut self,
        manager: &Manager,
        settings: &Disk,
        low: &[Filesystem],
        missing: Option<&Path>,
        recovered: bool,
    ) -> bool {
        let previous = manager.disk_status.borrow().clone();
        if recovered {
            if previous.is_none() {
                return true;
            }
            let message = format!(
                "Disk space recovered on {}",
                shoal_core::process::machine::hostname()
            );
            if !record(manager, message).await {
                publish(
                    manager,
                    settings,
                    &manager.paths.state,
                    None,
                    DiskProblem::StoreWriteFailed,
                    false,
                );
                return false;
            }
            self.delivered = None;
            return true;
        }
        if let Some(path) = missing {
            publish(
                manager,
                settings,
                path,
                None,
                DiskProblem::ReadingUnavailable,
                false,
            );
        } else if let Some(fs) = low
            .iter()
            .filter(|fs| fs.free < settings.cleanup_free_bytes())
            .min_by_key(|fs| fs.free)
        {
            let problem = previous
                .filter(|s| {
                    s.problem == DiskProblem::StoreWriteFailed && fs.path == manager.paths.state
                })
                .map_or(DiskProblem::LowSpace, |s| s.problem);
            publish(manager, settings, &fs.path, Some(fs.free), problem, true);
        }
        let current = manager.disk_status.borrow().clone();
        if let Some(status) = current {
            let key = (
                status.problem,
                status.path.clone(),
                status.cleanup_exhausted,
            );
            if self.delivered.as_ref() != Some(&key) && record(manager, status.to_string()).await {
                self.delivered = Some(key);
            }
        }
        false
    }
}

async fn record(manager: &Manager, message: String) -> bool {
    let alert = NewAlert::shoal(AlertKind::LoadWarning, About::default(), message);
    manager.notifications.record_for_user(alert).await.is_ok()
}
