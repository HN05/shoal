//! The queue entries tests record, and the rows they read where the queue
//! offers no operation that reads them.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row, params};
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::model::QueuedJob;
use shoal_protocol::state::{QueueKind, QueueState};
use shoal_protocol::time::UnixTime;
use shoal_store::jobs::JobColumns;

use super::record::StoredEntry;

/// An entry of the agent queue a test records.
pub struct QueueEntry {
    pub id: QueueEntryId,
    pub kind: QueueKind,
    pub state: QueueState,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    /// The execution a restore brings back.
    pub execution: Option<ExecutionId>,
    pub name: String,
    pub job: Option<QueuedJob>,
    /// Whether Shoal queued the restore on its own.
    pub automatic: bool,
    pub created_at: UnixTime,
}

impl QueueEntry {
    /// The entry `id` of `kind` in `state`, named after its ID, of no
    /// repository, space, execution or job, queued by the user at the
    /// epoch.
    pub fn new(id: &str, kind: QueueKind, state: QueueState) -> Self {
        Self {
            id: id.into(),
            kind,
            state,
            repository: None,
            space: None,
            execution: None,
            name: id.to_owned(),
            job: None,
            automatic: false,
            created_at: UnixTime::EPOCH,
        }
    }
}

/// Record `entry`, whose launch plans nothing and whose launch or restore
/// starts Claude Code, as a job's starts no agent.
pub fn queue_entry(db: &Connection, entry: &QueueEntry) -> Result<()> {
    let job = (entry.job.as_ref()).map(JobColumns::of);
    let (agent, plan) = match entry.kind {
        QueueKind::Launch => ("claude", Some(r#"{"launch":{}}"#)),
        QueueKind::Restore => ("claude", None),
        QueueKind::Job => ("", None),
        QueueKind::Command | QueueKind::SeedBuild => bail!("the queue keeps these in memory"),
    };
    let record = StoredEntry::new(entry.name.as_str().into(), agent.into(), entry.created_at);
    db.execute(
        "INSERT INTO agent_queue(id,kind,state,repository_id,space_id,execution_id,job,
            handle,automatic,plan,env,record)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            entry.id,
            entry.kind,
            entry.state,
            entry.repository,
            entry.space,
            entry.execution,
            job.as_ref().map(|job| &job.job),
            job.as_ref().map(|job| &job.handle),
            entry.automatic,
            plan,
            plan.map(|_| "{}"),
            record.json(),
        ],
    )?;
    Ok(())
}

/// What `read` reads of each launch queued in a chat, oldest first, while
/// it waits or starts.
pub fn chat_launches<T>(
    db: &Connection,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(db
        .prepare(
            "SELECT q.* FROM agent_queue q JOIN spaces s ON s.id=q.space_id
             WHERE q.kind='launch' AND s.id NOT IN (SELECT id FROM workspaces) ORDER BY q.seq",
        )?
        .query_map([], read)?
        .collect::<rusqlite::Result<_>>()?)
}

/// What `read` reads of the queue entry `id`, while it waits or starts.
pub fn entry<T>(
    db: &Connection,
    id: &str,
    read: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<T> {
    Ok(db.query_row("SELECT * FROM agent_queue WHERE id=?1", [id], read)?)
}

/// How many entries the queue records.
pub fn entry_count(db: &Connection) -> Result<usize> {
    let count: i64 = db.query_row("SELECT COUNT(*) FROM agent_queue", [], |row| row.get(0))?;
    Ok(usize::try_from(count)?)
}

#[cfg(test)]
mod tests;
