//! The triggers `[triggers.NAME]` configures: their runtime state and their
//! firings.
use std::collections::HashMap;

use anyhow::Result;
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::repository_ids::RepositoryId;
use tokio::sync::Notify;

use crate::{Runner, time::UnixTime};

mod commands;
mod configured;
mod continuation;
mod firing;
mod state;
mod timer;
mod unowned;
mod webhooks;

pub use configured::Configured;
pub use state::forget_repository;
pub use timer::run;
pub use webhooks::run as serve_webhooks;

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
    /// When the `unowned_issue` triggers last read their issues.
    surveyed: std::sync::Mutex<Option<UnixTime>>,
}

impl Triggers {
    pub(crate) fn wake(&self) {
        self.wake.notify_one();
    }

    /// Whether the `unowned_issue` triggers read their issues at `now`,
    /// once an interval after they last did.
    fn survey_due(&self, now: UnixTime) -> bool {
        let mut surveyed =
            (self.surveyed.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let due = surveyed.is_none_or(|last| now >= last + unowned::INTERVAL);
        if due {
            *surveyed = Some(now);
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
