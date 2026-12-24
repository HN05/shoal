//! Tells the user once when this machine has not worked a queue's review
//! verdicts out for a grace period, where that holds back the PRs that a
//! top-level reviewer alone cleared.
use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Instant,
};

use shoal_daemon_base::{alerts::About, callers::Caller};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{alerts::AlertKind, model::Repository};

use super::verdicts::Worked;
use crate::{Links, daemon::Daemon, merge_queue::rank::GRACE};

#[derive(Default)]
pub(crate) struct Unworked {
    /// Since when each repository has held PRs back, and whether the
    /// user heard of it.
    held: Mutex<HashMap<RepositoryId, (Instant, bool)>>,
}

impl Unworked {
    /// What to tell the user of `held_back`, once the PRs of `repository`
    /// have been held back for a grace period at `now`. A round that holds
    /// none back makes a later hold news again.
    pub(crate) fn news(
        &self,
        repository: &RepositoryId,
        held_back: Option<String>,
        now: Instant,
    ) -> Option<String> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(held_back) = held_back else {
            held.remove(repository);
            return None;
        };
        let (since, told) = held.entry(repository.clone()).or_insert((now, false));
        if *told || now.saturating_duration_since(*since) < GRACE {
            return None;
        }
        *told = true;
        Some(held_back)
    }
}

impl Links {
    /// Tells the user once the PRs `worked` leaves without verdicts have
    /// waited a grace period at `now`.
    pub(super) async fn report_unworked(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        worked: &Worked,
        now: Instant,
    ) {
        let required = merge_review_required(daemon, repository).await;
        let held_back = worked.held_back(repository.display_name(), required);
        if let Some(message) = (self.merge_queue_unworked).news(&repository.id, held_back, now) {
            tell(daemon, repository, message).await;
        }
    }
}

/// Whether this machine's settings for `repository` require a merge review.
/// Settings it cannot read require none here, since the driver reports them.
async fn merge_review_required(daemon: &dyn Daemon, repository: &Repository) -> bool {
    match daemon.settings().repository_settings(&repository.id).await {
        Ok(settings) => (daemon.reviews()).merge_review_required(&settings, Caller::root()),
        Err(_) => false,
    }
}

async fn tell(daemon: &dyn Daemon, repository: &Repository, message: String) {
    let name = repository.display_name();
    let about = About {
        name: None,
        id: None,
        subject: Some(name.to_owned()),
    };
    (daemon.alerts())
        .notify_about(about, AlertKind::MergeQueueStopped, message)
        .await;
}

#[cfg(test)]
mod tests;
