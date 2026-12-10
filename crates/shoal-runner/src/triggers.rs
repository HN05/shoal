//! The triggers `[triggers.NAME]` configures: their runtime state and their
//! firings.
use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::repository_ids::RepositoryId;
use tokio::sync::Notify;

use crate::{Runner, time::UnixTime};

mod commands;
mod configured;
mod continuation;
mod firing;
mod launching;
mod pull_requests;
pub(crate) mod state;
mod timer;
pub(crate) mod unowned;
mod webhooks;

pub use configured::Configured;
pub use state::forget_repository;
pub use timer::run;
pub use webhooks::run as serve_webhooks;

/// How often the polling sources, `unowned_issue` and `pull_request`, read
/// the forge.
const POLL_INTERVAL: Duration = Duration::from_secs(60);

impl Runner {
    /// Have the triggers' loop read the triggers and their state again
    /// now, as after a change of the config.
    pub fn wake_triggers(&self) {
        self.triggers.wake();
    }

    /// Claim the triggers' firings, held through each firing and each pass
    /// of the loop, so a trigger never fires twice for one time.
    async fn claim_firing(&self) -> Result<Claim> {
        self.claims
            .take(Wanted::sole(ClaimKind::TriggerFiring))
            .await
    }
}

/// What the triggers' background loop shares with requests.
#[derive(Default)]
pub(crate) struct Triggers {
    /// Wakes the loop for a changed config or runtime state.
    wake: Notify,
    /// Why each repository's triggers could not be read, last time.
    unreadable: std::sync::Mutex<HashMap<RepositoryId, String>>,
    /// When the polling sources last read the forge.
    polled: std::sync::Mutex<Option<UnixTime>>,
}

impl Triggers {
    pub(crate) fn wake(&self) {
        self.wake.notify_one();
    }

    /// Whether the polling sources read the forge at `now`, once an
    /// interval after they last did.
    fn poll_due(&self, now: UnixTime) -> bool {
        let mut polled = (self.polled.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let due = polled.is_none_or(|last| now >= last + POLL_INTERVAL);
        if due {
            *polled = Some(now);
        }
        due
    }

    /// Record how reading `repository`'s triggers went, returning whether
    /// it failed otherwise than last time, so the log names each failure
    /// once.
    fn read(&self, repository: &RepositoryId, error: Option<String>) -> bool {
        let mut unreadable =
            (self.unreadable.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        match error {
            Some(error) => unreadable.insert(repository.clone(), error.clone()) != Some(error),
            None => {
                unreadable.remove(repository);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
