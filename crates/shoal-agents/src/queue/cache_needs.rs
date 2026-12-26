//! The waiting work that may wait for the warmings of its repository's
//! caches, and what it needs of them.
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::warmth::Demand;
use shoal_store::State;

use super::state::{OneShotWork, WaitingOneShot};
use crate::{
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
            })
        });
    entries.chain(oneshots.iter().filter_map(run)).collect()
}

/// A paused command's resume waits for no warming: it has started.
fn run(oneshot: &WaitingOneShot) -> Option<Consumer> {
    let OneShotWork::Measured(measured) = &oneshot.work else {
        return None;
    };
    (!oneshot.resume && !measured.needs.is_empty()).then(|| Consumer {
        entry: oneshot.id.clone(),
        repository: oneshot.repository.clone(),
        since: oneshot.requested_at,
        work: ConsumerWork::Run(measured.needs.clone()),
    })
}

#[cfg(test)]
mod tests;
