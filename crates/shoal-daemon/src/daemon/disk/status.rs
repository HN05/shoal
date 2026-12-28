use super::{Disk, Filesystem, Manager};
use crate::daemon::log;
use crate::daemon::notifications::{About, AlertKind};
use crate::model::{DiskProblem, DiskStatus};
use shoal_daemon_base::alerts::NewAlert;
use shoal_daemon_base::conditions::{self, Condition, Ongoing};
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

/// Publish what this check found and tell of it, returning whether disk
/// space has recovered, which waits until the news of it is recorded.
pub(super) async fn update(
    manager: &Manager,
    settings: &Disk,
    low: &[Filesystem],
    missing: Option<&Path>,
    recovered: bool,
) -> bool {
    if recovered {
        return tell_recovered(manager, settings).await;
    }
    let previous = manager.disk_status.borrow().clone();
    if let Some(path) = missing {
        let problem = DiskProblem::ReadingUnavailable;
        publish(manager, settings, path, None, problem, false);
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
        tell(manager, &status).await;
    }
    false
}

/// Tell this machine's owner and agents of `status`, once each until disk
/// space recovers. A failure waits for the next check.
async fn tell(manager: &Manager, status: &DiskStatus) {
    if let Err(error) = (manager.coordination)
        .tell_machine(manager, news(status))
        .await
    {
        log!("disk protection not reported: {error:#}");
    }
}

fn news(status: &DiskStatus) -> NewAlert {
    let cleanup = if status.cleanup_exhausted {
        " after cleanup"
    } else {
        ""
    };
    let cause = format!("{:?} at {}{cleanup}", status.problem, status.path);
    let shown = DiskStatus {
        cleanup_exhausted: false,
        ..status.clone()
    };
    let shortfall = status.shortfall();
    let message = match &shortfall {
        Some(_) => format!("{shown}\n  Cleanup fell short."),
        None => shown.to_string(),
    };
    let mut news = NewAlert::shoal(AlertKind::LoadWarning, About::default(), message)
        .while_ongoing(Ongoing::new(Condition::DiskProtection, cause));
    news.owner_step = shortfall.map(|amount| format!("Free {amount} more."));
    news
}

/// Tell that disk space recovered, which commits a write, so a store that
/// still takes none has not recovered.
async fn tell_recovered(manager: &Manager, settings: &Disk) -> bool {
    let reported = conditions::ended(&manager.store.state(), Condition::DiskProtection, |_| false);
    if manager.disk_status.borrow().is_none() && reported.is_empty() {
        return true;
    }
    let machine = shoal_core::process::machine::hostname();
    let news = NewAlert::shoal(
        AlertKind::LoadWarning,
        About::default(),
        format!("Disk space recovered on {machine}"),
    );
    let told = async {
        manager.coordination.tell_machine(manager, news).await?;
        conditions::end(&manager.store, Condition::DiskProtection, |_| false).await
    };
    if let Err(error) = told.await {
        log!("disk recovery not recorded: {error:#}");
        let problem = DiskProblem::StoreWriteFailed;
        publish(
            manager,
            settings,
            &manager.paths.state,
            None,
            problem,
            false,
        );
        return false;
    }
    true
}

#[cfg(test)]
mod tests;
