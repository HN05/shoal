//! The seed builds that `shoal queue start` starts in place of work that
//! waits for them.
use anyhow::{Result, ensure};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};

use super::state::{MeasuredKind, OneShotWork, WaitingOneShot};
use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{EntryWait, HeldBy, QueueEntry};

impl Agents {
    /// Start the seed builds that `entry` waits for, unless they run
    /// already, returning `entry` as it waits on for the seeds; none while
    /// `entry` waits for no seed build. Requires the queue gate.
    pub(super) async fn start_seed_first(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
    ) -> Result<Option<QueueEntry>> {
        let ranked = self.ranked_queue(daemon).await?;
        let awaited = (ranked.iter().find(|ranked| ranked.id == entry.id))
            .map(|ranked| ranked.awaited_seeds.as_slice())
            .unwrap_or_default();
        let (false, Some(repository)) = (awaited.is_empty(), &entry.repository_id) else {
            return Ok(None);
        };
        let oneshots = self.agent_queue.waiting_oneshots();
        for seed in waiting_seed_builds(&oneshots, repository, awaited) {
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

/// The seed builds of `repository` that warm the `awaited` caches, among
/// the waiting `oneshots`.
fn waiting_seed_builds(
    oneshots: &[WaitingOneShot],
    repository: &RepositoryId,
    awaited: &[String],
) -> Vec<QueueEntryId> {
    let warms_awaited = |oneshot: &&WaitingOneShot| {
        let OneShotWork::Measured(measured) = &oneshot.work else {
            return false;
        };
        let MeasuredKind::SeedBuild { cache, .. } = &measured.kind else {
            return false;
        };
        oneshot.repository == *repository && awaited.contains(cache)
    };
    (oneshots.iter().filter(warms_awaited))
        .map(|oneshot| oneshot.id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
