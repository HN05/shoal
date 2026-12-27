//! The waiting work that may wait for the warmings of its repository's
//! caches, and what it needs of them.
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    exclusive::WhenBusy,
    warmth::{AwaitedWarming, Demand},
};
use shoal_store::State;

use super::state::{Measured, MeasuredKind, OneShotWork, WaitingOneShot};
use crate::{
    cache_claims,
    model::QueuedJob,
    state::{QueueKind, QueueState},
};

/// The caches a command or warming needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheNeeds {
    /// A command on the host, to which outputs are useful as far as they were
    /// built from the build inputs of the commit it runs at, the default
    /// branch's tip where none.
    Command {
        demands: Vec<Demand>,
        revision: Option<String>,
    },
    /// A warming, which starts from the newest outputs.
    Warming(Vec<Demand>),
}

impl Default for CacheNeeds {
    fn default() -> Self {
        Self::Command {
            demands: Vec::new(),
            revision: None,
        }
    }
}

impl CacheNeeds {
    fn is_empty(&self) -> bool {
        match self {
            Self::Command { demands, .. } | Self::Warming(demands) => demands.is_empty(),
        }
    }
}

/// A waiting entry that may wait for warmings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consumer {
    pub entry: QueueEntryId,
    pub repository: RepositoryId,
    /// When its patience began.
    pub since: UnixTime,
    pub work: ConsumerWork,
    /// The warmings that hold exclusive caches it needs, which it waits for
    /// whatever its patience.
    pub behind: Vec<AwaitedWarming>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsumerWork {
    /// A CI job, which builds its run's commit, on the host or in its
    /// workspace's containers as its labels ask.
    Job(QueuedJob),
    /// A launch in the space, which may wait for its worktree.
    Launch(SpaceId),
    /// A command or warming, which says what it needs.
    Run(CacheNeeds),
}

/// The waiting entries, the queue's and `oneshots`, that may wait for
/// warmings.
pub fn consumers(state: &State, oneshots: &[WaitingOneShot]) -> Vec<Consumer> {
    let entries = (super::store::record::entries(state).into_iter())
        .filter(|entry| entry.state() == QueueState::Queued)
        .filter_map(|entry| {
            let work = match (entry.kind(), entry.core.queued_job(), &entry.core.space_id) {
                (QueueKind::Job, Some(job), _) => ConsumerWork::Job(job),
                (QueueKind::Launch, _, Some(space)) => ConsumerWork::Launch(space.clone()),
                _ => return None,
            };
            Some(Consumer {
                entry: entry.core.id.clone(),
                repository: entry.core.repository_id.clone()?,
                since: entry.queued.entry().created_at,
                work,
                behind: Vec::new(),
            })
        });
    let runs = (oneshots.iter()).filter_map(|oneshot| run(state, oneshot));
    entries.chain(runs).collect()
}

/// A paused command's resume waits for no warming: it has started.
fn run(state: &State, oneshot: &WaitingOneShot) -> Option<Consumer> {
    let OneShotWork::Measured(measured) = &oneshot.work else {
        return None;
    };
    if oneshot.resume {
        return None;
    }
    let behind = warmings_ahead(state, &oneshot.repository, measured);
    (!measured.needs.is_empty() || !behind.is_empty()).then(|| Consumer {
        entry: oneshot.id.clone(),
        repository: oneshot.repository.clone(),
        since: oneshot.requested_at,
        work: ConsumerWork::Run(measured.needs.clone()),
        behind,
    })
}

/// The warmings that hold exclusive caches which `measured` waits for. Its
/// own cache's earlier warming is not one, since that ranks nowhere.
fn warmings_ahead(
    state: &State,
    repository: &RepositoryId,
    measured: &Measured,
) -> Vec<AwaitedWarming> {
    let awaited: Vec<String> = (measured.exclusive.iter())
        .filter(|need| need.when_busy == WhenBusy::Wait)
        .map(|need| need.cache.clone())
        .collect();
    let own = match &measured.kind {
        MeasuredKind::SeedBuild { cache, .. } => Some(cache),
        MeasuredKind::Command(_) => None,
    };
    (cache_claims::warmings_holding(state, repository, &awaited).into_iter())
        .filter(|cache| Some(cache) != own)
        .map(|cache| AwaitedWarming { cache, until: None })
        .collect()
}

#[cfg(test)]
mod tests;
