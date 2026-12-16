//! The seed build that `shoal queue start` starts in place of work that
//! waits for it.
use anyhow::{Result, ensure};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_schedule::scheduler::Ranked;

use super::state::{MeasuredKind, OneShotWork, WaitingOneShot};
use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{EntryWait, HeldBy, QueueEntry};

impl Agents {
    /// Start the seed build that `entry` waits for, unless it runs
    /// already, returning `entry` as it waits on for the seed; none while
    /// `entry` waits for no seed build. Requires the queue gate.
    pub(super) async fn start_seed_first(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
    ) -> Result<Option<QueueEntry>> {
        let ranked = self.ranked_queue(daemon).await?;
        let awaits = |ranked: &Ranked| ranked.id == entry.id && ranked.awaits_seed;
        let (true, Some(repository)) = (ranked.iter().any(awaits), &entry.repository_id) else {
            return Ok(None);
        };
        let oneshots = self.agent_queue.waiting_oneshots();
        if let Some(seed) = waiting_seed_build(&oneshots, repository) {
            ensure!(
                self.agent_queue.admit_oneshot(&seed) == Some(true),
                "the seed build {} waits for is no longer waiting",
                entry.name
            );
        }
        let mut entry = entry.clone();
        entry.wait = Some(EntryWait::Held {
            held_by: HeldBy::SeedBuild,
            machine: None,
        });
        Ok(Some(entry))
    }
}

/// The seed build of `repository` among the waiting `oneshots`.
fn waiting_seed_build(
    oneshots: &[WaitingOneShot],
    repository: &RepositoryId,
) -> Option<QueueEntryId> {
    let seed_build = |oneshot: &&WaitingOneShot| {
        oneshot.repository == *repository
            && matches!(
                &oneshot.work,
                OneShotWork::Measured(measured) if matches!(measured.kind, MeasuredKind::SeedBuild(_))
            )
    };
    (oneshots.iter().find(seed_build)).map(|oneshot| oneshot.id.clone())
}

#[cfg(test)]
mod tests;
