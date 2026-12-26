//! The seed builds that `shoal queue start` starts in place of work that
//! waits for them.
use anyhow::{Result, ensure};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};

use shoal_schedule::{scheduler::Ranked, warmth::AwaitedWarming};

use super::dispatch::warming_hold;
use super::state::{Measured, MeasuredKind, OneShotWork, WaitingOneShot};
use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{EntryWait, QueueEntry};

impl Agents {
    /// Start the seed builds that `entry` waits for, or those they wait for
    /// themselves, unless they run already, returning `entry` as it waits on
    /// for the seeds; none while `entry` waits for no seed build. Requires the
    /// queue gate.
    pub(super) async fn start_seed_first(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
    ) -> Result<Option<QueueEntry>> {
        let ranked = self.ranked_queue(daemon).await?;
        let awaited = (ranked.iter().find(|ranked| ranked.id == entry.id))
            .map(|ranked| ranked.awaits.as_slice())
            .unwrap_or_default();
        let (false, Some(repository)) = (awaited.is_empty(), &entry.repository_id) else {
            return Ok(None);
        };
        let oneshots = self.agent_queue.waiting_oneshots();
        for seed in waiting_seed_builds(&oneshots, &ranked, repository, awaited) {
            ensure!(
                self.agent_queue.admit_oneshot(&seed) == Some(true),
                "the seed build {} waits for is no longer waiting",
                entry.name
            );
        }
        let mut entry = entry.clone();
        entry.wait = Some(EntryWait::Held {
            held_by: warming_hold(awaited),
            machine: None,
        });
        Ok(Some(entry))
    }
}

/// The seed builds of `repository` among the waiting `oneshots` that warm
/// the `awaited` caches and that `ranked` says wait for no other warming, and
/// in place of each that does, those it waits for.
fn waiting_seed_builds(
    oneshots: &[WaitingOneShot],
    ranked: &[Ranked],
    repository: &RepositoryId,
    awaited: &[AwaitedWarming],
) -> Vec<QueueEntryId> {
    let awaited_by = |id: &QueueEntryId| {
        let ranked = ranked.iter().find(|ranked| ranked.id == *id);
        ranked.map_or(&[][..], |ranked| &ranked.awaits)
    };
    let mut wanted: Vec<&str> = awaited.iter().map(|awaited| &*awaited.cache).collect();
    let mut starting = Vec::new();
    let mut next = 0;
    while let Some(cache) = wanted.get(next).copied() {
        next += 1;
        let warming = (oneshots.iter())
            .find(|oneshot| oneshot.repository == *repository && warmed(oneshot) == Some(cache));
        let Some(warming) = warming else {
            continue;
        };
        let needs = awaited_by(&warming.id);
        if needs.is_empty() {
            starting.push(warming.id.clone());
        }
        for need in needs {
            if !wanted.contains(&&*need.cache) {
                wanted.push(&need.cache);
            }
        }
    }
    starting
}

/// The cache the waiting `oneshot` warms, if any.
fn warmed(oneshot: &WaitingOneShot) -> Option<&str> {
    match &oneshot.work {
        OneShotWork::Measured(Measured {
            kind: MeasuredKind::SeedBuild { cache, .. },
            ..
        }) => Some(cache),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
