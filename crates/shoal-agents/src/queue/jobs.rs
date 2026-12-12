//! The queue's CI job entries, which the runner queues, admits and forgets.
use super::store::record::{self, StoredEntry, StoredQueued};
use shoal_store::agent_queue::{EntryState, Starts, StoredQueueEntry};
use shoal_store::jobs::StoredJob;
use shoal_store::{State, Write};
use std::collections::HashSet;

use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{space_names::SpaceName, time::UnixTime};

use shoal_daemon_base::jobs::SpaceJob;

use crate::{
    model::QueuedJob,
    state::{QueueKind, QueueState},
};

/// A job's entry in the queue.
#[derive(Debug, Clone)]
pub struct JobEntry {
    pub id: QueueEntryId,
    pub repository: RepositoryId,
    pub name: SpaceName,
    pub job: QueuedJob,
    /// The space recorded for the job, which its entry names.
    pub space: Option<SpaceId>,
}

/// Queue `job` of `repository` behind the work already waiting, in the
/// space recorded for it.
pub fn queue(tx: &Write<'_>, repository: &RepositoryId, job: &QueuedJob, space: &SpaceId) {
    let name = SpaceName::derive(&format!("ci-{}-{}", job.job.name, job.job.id), "workspace");
    let entry = StoredEntry::new(
        name,
        crate::agent::Agent::unchecked(String::new()),
        UnixTime::now(),
    );
    let row = StoredQueueEntry {
        id: QueueEntryId::generate(),
        number: record::next_number(tx),
        state: EntryState::Queued,
        starts: Starts::Job {
            job: Box::new(StoredJob::of(job)),
            handle: job.job.handle.clone(),
        },
        repository_id: Some(repository.clone()),
        space_id: Some(space.clone()),
        scope_space_id: None,
    };
    record::insert(tx, row, StoredQueued::Job(record::JobEntry { entry }));
}

/// The job entries in `state`, of every repository or of `repository`
/// alone, in the order they joined the queue.
pub fn in_state(
    records: &State,
    state: QueueState,
    repository: Option<&RepositoryId>,
) -> Vec<JobEntry> {
    (record::entries(records).into_iter())
        .filter(|entry| entry.state() == state)
        .filter_map(|entry| {
            let entry_repository = entry.core.repository_id.as_ref()?;
            if repository.is_some_and(|repository| repository != entry_repository) {
                return None;
            }
            Some(JobEntry {
                id: entry.core.id.clone(),
                repository: entry_repository.clone(),
                name: entry.queued.entry().name.clone(),
                job: entry.core.queued_job()?,
                space: entry.core.space_id.clone(),
            })
        })
        .collect()
}

/// The job entries of `repository`, waiting or admitted.
fn of_repository<'s>(
    state: &'s State,
    repository: &RepositoryId,
) -> impl Iterator<Item = &'s StoredQueueEntry> {
    (shoal_store::agent_queue::of_repository(state, repository).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Job)
}

/// The job entry `id`, waiting or admitted.
fn job_entry<'s>(state: &'s State, id: &QueueEntryId) -> Option<&'s StoredQueueEntry> {
    shoal_store::agent_queue::get(state, id).filter(|entry| entry.kind() == QueueKind::Job)
}

/// Forget the job entry `id`, waiting or admitted.
pub fn remove(tx: &Write<'_>, id: &QueueEntryId) {
    if job_entry(&tx.state(), id).is_some() {
        record::remove(tx, id);
    }
}

/// Forget every job entry of `repository`, returning the spaces they
/// named.
pub fn forget_all(tx: &Write<'_>, repository: &RepositoryId) -> Vec<SpaceId> {
    let state = tx.state();
    let mut spaces = Vec::new();
    for entry in of_repository(&state, repository) {
        record::remove(tx, &entry.id);
        spaces.extend(entry.space_id.clone());
    }
    spaces
}

/// The job entries [`forget_unlisted`] keeps and the spaces of those it
/// forgot.
#[derive(Debug, Default)]
pub struct Unlisted {
    /// The handles of the jobs it keeps: listed, or admitted.
    pub kept: HashSet<String>,
    pub forgotten: Vec<SpaceId>,
}

/// Forget `repository`'s waiting job entries whose handles are not among
/// `listed`.
pub fn forget_unlisted(
    tx: &Write<'_>,
    repository: &RepositoryId,
    listed: &HashSet<String>,
) -> Unlisted {
    let state = tx.state();
    let mut unlisted = Unlisted::default();
    for entry in of_repository(&state, repository) {
        let Starts::Job { handle, .. } = &entry.starts else {
            continue;
        };
        if entry.state == EntryState::Queued && !listed.contains(handle) {
            record::remove(tx, &entry.id);
            unlisted.forgotten.extend(entry.space_id.clone());
        } else {
            unlisted.kept.insert(handle.clone());
        }
    }
    unlisted
}

/// The space the job entry `id` names, if it is still queued or admitted.
pub fn space_of(state: &State, id: &QueueEntryId) -> Option<SpaceId> {
    job_entry(state, id)?.space_id.clone()
}

/// The job entry that names the space `space`, if one does.
pub fn entry_of_space(state: &State, space: &SpaceId) -> Option<SpaceJob> {
    (shoal_store::agent_queue::of_space(state, space).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Job)
        .find_map(|entry| {
            Some(SpaceJob {
                entry: entry.id.clone(),
                state: entry.state.into(),
                repository: entry.repository_id.clone()?,
            })
        })
}

/// The spaces the job entries name, waiting or admitted.
pub fn spaces(state: &State) -> HashSet<SpaceId> {
    (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.kind() == QueueKind::Job)
        .filter_map(|entry| entry.space_id.clone())
        .collect()
}

#[cfg(test)]
mod tests;
