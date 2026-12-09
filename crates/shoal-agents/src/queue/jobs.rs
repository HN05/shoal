//! The queue's CI job entries, which the runner queues, admits and forgets.
use super::store::record::{self, StoredEntry, StoredQueued};
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{space_names::SpaceName, time::UnixTime};

use shoal_daemon_base::jobs::SpaceJob;
use shoal_store::jobs::JobColumns;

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
pub fn queue(
    db: &Write<'_>,
    repository: &RepositoryId,
    job: &QueuedJob,
    space: &SpaceId,
) -> Result<()> {
    let name = SpaceName::derive(&format!("ci-{}-{}", job.job.name, job.job.id), "workspace");
    let columns = JobColumns::of(job);
    let entry = StoredEntry::new(
        name,
        crate::agent::Agent::unchecked(String::new()),
        UnixTime::now(),
    );
    let id = QueueEntryId::generate();
    db.execute(
        "INSERT INTO agent_queue(id,kind,repository_id,state,job,handle,space_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            id,
            QueueKind::Job,
            repository,
            QueueState::Queued,
            columns.job,
            columns.handle,
            space,
        ],
    )?;
    record::put(db, &id, &StoredQueued::Job(record::JobEntry { entry }))?;
    Ok(())
}

/// The job entries in `state`, of every repository or of `repository`
/// alone.
pub fn in_state(
    db: &Connection,
    state: QueueState,
    repository: Option<&RepositoryId>,
) -> Result<Vec<JobEntry>> {
    Ok(db
        .prepare(
            "SELECT id,repository_id,(SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record,job,handle,space_id FROM agent_queue
             WHERE kind=?1 AND state=?2 AND (?3 IS NULL OR repository_id=?3)
             ORDER BY seq",
        )?
        .query_map(params![QueueKind::Job, state, repository], |row| {
            Ok(JobEntry {
                id: row.get("id")?,
                repository: row.get("repository_id")?,
                name: super::store::record::of(row)?.name,
                job: shoal_store::jobs::job(row)?,
                space: row.get("space_id")?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Forget the job entry `id`, waiting or admitted.
pub fn remove(db: &Write<'_>, id: &QueueEntryId) -> Result<()> {
    db.execute(
        "DELETE FROM agent_queue WHERE id=?1 AND kind=?2",
        params![id, QueueKind::Job],
    )?;
    Ok(())
}

/// Forget every job entry of `repository`, returning the spaces they
/// named.
pub fn forget_all(db: &Write<'_>, repository: &RepositoryId) -> Result<Vec<SpaceId>> {
    Ok(db
        .prepare("DELETE FROM agent_queue WHERE repository_id=?1 AND kind=?2 RETURNING space_id")?
        .query_map(params![repository, QueueKind::Job], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<Option<SpaceId>>>>()?
        .into_iter()
        .flatten()
        .collect())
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
    db: &Write<'_>,
    repository: &RepositoryId,
    listed: &HashSet<String>,
) -> Result<Unlisted> {
    let mut unlisted = Unlisted::default();
    for entry in handled_entries(db, repository)? {
        if entry.state == QueueState::Queued && !listed.contains(&entry.handle) {
            remove(db, &entry.id)?;
            unlisted.forgotten.extend(entry.space);
        } else {
            unlisted.kept.insert(entry.handle);
        }
    }
    Ok(unlisted)
}

/// The space the job entry `id` names, if it is still queued or admitted.
pub fn space_of(db: &Connection, id: &QueueEntryId) -> Result<Option<SpaceId>> {
    let space: Option<Option<SpaceId>> = db
        .query_row(
            "SELECT space_id FROM agent_queue WHERE id=?1 AND kind=?2",
            params![id, QueueKind::Job],
            |row| row.get(0),
        )
        .optional()?;
    Ok(space.flatten())
}

/// The job entry that names the space `space`, if one does.
pub fn entry_of_space(db: &Connection, space: &SpaceId) -> Result<Option<SpaceJob>> {
    Ok(db
        .query_row(
            "SELECT id,state,repository_id FROM agent_queue WHERE space_id=?1 AND kind=?2",
            params![space, QueueKind::Job],
            |row| {
                Ok(SpaceJob {
                    entry: row.get(0)?,
                    state: row.get(1)?,
                    repository: row.get(2)?,
                })
            },
        )
        .optional()?)
}

/// The spaces the job entries name, waiting or admitted.
pub fn spaces(db: &Connection) -> Result<HashSet<SpaceId>> {
    Ok(db
        .prepare("SELECT space_id FROM agent_queue WHERE kind=?1 AND space_id IS NOT NULL")?
        .query_map([QueueKind::Job], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A job entry with the forge's handle of its job.
struct HandledEntry {
    id: QueueEntryId,
    handle: String,
    state: QueueState,
    space: Option<SpaceId>,
}

/// Each job entry of `repository`, waiting or admitted, with its job's
/// handle.
fn handled_entries(db: &Connection, repository: &RepositoryId) -> Result<Vec<HandledEntry>> {
    Ok(db
        .prepare(
            "SELECT id,handle,state,space_id FROM agent_queue WHERE repository_id=?1 AND kind=?2",
        )?
        .query_map(params![repository, QueueKind::Job], |row| {
            Ok(HandledEntry {
                id: row.get(0)?,
                handle: row.get(1)?,
                state: row.get(2)?,
                space: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
