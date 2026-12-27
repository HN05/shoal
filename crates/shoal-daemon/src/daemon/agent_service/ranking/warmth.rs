//! The warmings each waiting entry waits for, as the caches it needs and its
//! patience say.
use std::collections::HashMap;

use anyhow::Result;
use shoal_agents::queue::{
    cache_needs::{self, CacheNeeds, ConsumerWork},
    state::WaitingOneShot,
};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::{model::in_workspace_containers, time::UnixTime};
use shoal_repositories::{
    Repositories,
    seed::waits::{Demands, WorkPlace, demands_of},
};
use shoal_schedule::{
    snapshot::Snapshot,
    warmth::{AwaitedWarming, Demand},
};
use shoal_spaces::workspace::{SeededRevision, seeded_revision};
use shoal_store::State;

use super::Settings;

/// A waiting entry with what decides its warmings.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Consumer {
    entry: QueueEntryId,
    pub(super) repository: RepositoryId,
    since: UnixTime,
    needs: Needs,
    behind: Vec<AwaitedWarming>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Needs {
    /// The preparation of its worktree waits for these already.
    Preparing(Vec<AwaitedWarming>),
    /// The caches new worktrees start from, for one that will check this out.
    Worktree(SeededRevision),
    /// The caches a CI job starts from.
    Job { commit: String, place: WorkPlace },
    /// Those a command or warming named.
    Named(CacheNeeds),
}

/// The waiting entries, the queue's and `oneshots`, that may wait for
/// warmings.
pub(super) fn consumers(
    state: &State,
    oneshots: &[WaitingOneShot],
    repositories: &Repositories,
) -> Result<Vec<Consumer>> {
    let mut consumers = Vec::new();
    for consumer in cache_needs::consumers(state, oneshots) {
        let needs = match consumer.work {
            ConsumerWork::Job(job) => Needs::Job {
                commit: job.run.commit.to_string(),
                place: place_of(in_workspace_containers(&job.job.labels)),
            },
            ConsumerWork::Run(needs) => Needs::Named(needs),
            ConsumerWork::Launch(space) => {
                let preparing = repositories.prepares_for_seed_build(&space);
                match (preparing.is_empty(), seeded_revision(state, &space)?) {
                    (false, _) => Needs::Preparing(preparing),
                    (true, Some(revision)) => Needs::Worktree(revision),
                    // Its worktree exists, or starts from no seed.
                    (true, None) => continue,
                }
            }
        };
        consumers.push(Consumer {
            entry: consumer.entry,
            repository: consumer.repository,
            since: consumer.since,
            needs,
            behind: consumer.behind,
        });
    }
    Ok(consumers)
}

/// Give each entry of `snapshot` the warmings its consumer waits for `now`,
/// under its repository's `settings`. One whose settings do not resolve
/// waits for none.
pub(super) fn place(
    snapshot: &mut Snapshot,
    consumers: Vec<Consumer>,
    settings: &Settings,
    (repositories, now): (&Repositories, UnixTime),
) {
    let mut entries: HashMap<_, _> = (snapshot.entries.iter_mut())
        .map(|entry| (entry.id.clone(), &mut entry.awaits))
        .collect();
    for consumer in consumers {
        let Some(awaits) = entries.get_mut(&consumer.entry) else {
            continue;
        };
        let open = |caches| Demands {
            caches,
            since: consumer.since,
            now,
        };
        let awaited = match demanded(&consumer, settings) {
            Demanded::Awaited(awaited) => awaited,
            Demanded::Open(caches, revision, place) => {
                let work = (revision.as_deref(), place);
                repositories.awaited_seed_builds(&consumer.repository, &open(&caches), work)
            }
            Demanded::Newest(caches) => {
                repositories.awaited_by_warming(&consumer.repository, &open(&caches))
            }
        };
        **awaits = with_holders(awaited, consumer.behind);
    }
}

/// The warmings `awaited` for their outputs with those `behind` which the
/// work waits for an exclusive cache, which no patience ends.
fn with_holders(
    mut awaited: Vec<AwaitedWarming>,
    behind: Vec<AwaitedWarming>,
) -> Vec<AwaitedWarming> {
    awaited.retain(|warming| !behind.iter().any(|holder| holder.cache == warming.cache));
    awaited.extend(behind);
    awaited
}

/// What a consumer asks of its repository's warmings.
#[derive(Debug, PartialEq, Eq)]
enum Demanded {
    /// It waits for these.
    Awaited(Vec<AwaitedWarming>),
    /// It waits for those of these caches that bring its revision, the default
    /// branch's tip where none, useful outputs where it runs.
    Open(Vec<Demand>, Option<String>, WorkPlace),
    /// It waits for every one of these caches that is about to warm.
    Newest(Vec<Demand>),
}

fn demanded(consumer: &Consumer, settings: &Settings) -> Demanded {
    let settings = settings.get(&consumer.repository).and_then(Option::as_ref);
    match &consumer.needs {
        Needs::Preparing(awaited) => Demanded::Awaited(awaited.clone()),
        Needs::Worktree(revision) => {
            let caches = settings.map(|settings| settings.worktree_caches());
            let revision = match revision {
                SeededRevision::DefaultBranch => None,
                SeededRevision::Named(revision) => Some(revision.clone()),
            };
            let demands = demands_of(&caches.unwrap_or_default());
            Demanded::Open(demands, revision, WorkPlace::Host)
        }
        Needs::Job { commit, place } => {
            let caches = settings.map(|settings| settings.job_caches());
            let demands = demands_of(&caches.unwrap_or_default());
            Demanded::Open(demands, Some(commit.clone()), *place)
        }
        Needs::Named(CacheNeeds::Command { demands, revision }) => {
            Demanded::Open(demands.clone(), revision.clone(), WorkPlace::Host)
        }
        Needs::Named(CacheNeeds::Warming(demands)) => Demanded::Newest(demands.clone()),
    }
}

fn place_of(in_containers: bool) -> WorkPlace {
    match in_containers {
        true => WorkPlace::JobContainers,
        false => WorkPlace::Host,
    }
}

#[cfg(test)]
mod tests;
