//! Tells the user once when this machine has not worked a queue's review
//! verdicts out for a grace period, where that holds back the PRs that a
//! top-level reviewer alone cleared.
use std::time::Instant;

use shoal_daemon_base::callers::Caller;
use shoal_protocol::model::Repository;

use super::{
    lasting::{Kind, Met, Trouble},
    problems::tell_lasting,
    verdicts::Worked,
};
use crate::{Links, daemon::Daemon};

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
        let held_back =
            (worked.held_back(repository.display_name(), required)).map(|message| Trouble {
                kinds: vec![Unworked],
                message,
            });
        let (lasting, met) = (&self.merge_queue_unworked, Met::All(held_back));
        tell_lasting((daemon, &self.store), repository, lasting, met, now).await;
    }
}

/// Verdicts that hold PRs back, the one kind of this trouble.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Unworked;

impl Kind for Unworked {
    fn cause(&self) -> String {
        "verdicts".to_owned()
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
