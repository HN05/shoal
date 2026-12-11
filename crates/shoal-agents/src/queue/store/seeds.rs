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
use shoal_store::Read;
use shoal_store::jobs::JobColumns;

use std::collections::BTreeMap;

use shoal_store::records::Json;

use super::record::{JobEntry, LaunchEntry, QueuedRecord, RestoreEntry, StoredEntry, StoredQueued};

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
    let claude = || {
        StoredEntry::new(
            entry.name.as_str().into(),
            "claude".into(),
            entry.created_at,
        )
    };
    let queued = match entry.kind {
        QueueKind::Launch => StoredQueued::Launch(Box::new(LaunchEntry {
            entry: claude(),
            plan: serde_json::from_value(serde_json::json!({"launch": {}}))?,
            env: BTreeMap::new(),
            narrowing: BTreeMap::new(),
            issue_labels: Vec::new(),
            source: None,
            priority: None,
        })),
        QueueKind::Restore => StoredQueued::Restore(RestoreEntry {
            entry: claude(),
            env: None,
            automatic: entry.automatic,
            by_user: false,
        }),
        QueueKind::Job => StoredQueued::Job(JobEntry {
            entry: StoredEntry {
                agent: "".into(),
                ..claude()
            },
        }),
        QueueKind::Command | QueueKind::SeedBuild => bail!("the queue keeps these in memory"),
    };
    db.execute(
        "INSERT INTO agent_queue(id,kind,state,repository_id,space_id,execution_id,job,handle)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            entry.id,
            entry.kind,
            entry.state,
            entry.repository,
            entry.space,
            entry.execution,
            job.as_ref().map(|job| &job.job),
            job.as_ref().map(|job| &job.handle),
        ],
    )?;
    db.execute(
        "INSERT INTO queue_entries(entry_id,record) VALUES (?1,?2)",
        params![entry.id, Json::<QueuedRecord>::new(queued)],
    )?;
    Ok(())
}

/// Record `entry` with `record`, the JSON of its record, in place of the
/// one [`queue_entry`] gives it.
pub fn queue_entry_with(
    db: &Connection,
    entry: &QueueEntry,
    record: serde_json::Value,
) -> Result<()> {
    queue_entry(db, entry)?;
    let queued: StoredQueued = serde_json::from_value(record)?;
    anyhow::ensure!(queued.kind() == entry.kind, "the record is of another kind");
    db.execute(
        "UPDATE queue_entries SET record=?2 WHERE entry_id=?1",
        params![entry.id, Json::<QueuedRecord>::new(queued)],
    )?;
    Ok(())
}

/// What `read` reads of each launch queued in a chat, oldest first, while
/// it waits or starts.
pub fn chat_launches<T>(
    db: &Read<'_>,
    mut read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut statement = db.prepare(
        "SELECT q.*,(SELECT record FROM queue_entries WHERE entry_id=q.id) AS record
         FROM agent_queue q WHERE q.kind='launch' ORDER BY q.seq",
    )?;
    let mut rows = statement.query([])?;
    let mut launches = Vec::new();
    while let Some(row) = rows.next()? {
        let space: Option<SpaceId> = row.get("space_id")?;
        if let Some(space) = space
            && shoal_store::spaces::is_chat(db.state(), &space)
        {
            launches.push(read(row)?);
        }
    }
    Ok(launches)
}

/// What `read` reads of the queue entry `id`, while it waits or starts.
pub fn entry<T>(
    db: &Connection,
    id: &str,
    read: impl FnOnce(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<T> {
    Ok(db.query_row(
        "SELECT *,(SELECT record FROM queue_entries WHERE entry_id=agent_queue.id) AS record
         FROM agent_queue WHERE id=?1",
        [id],
        read,
    )?)
}

/// How many entries the queue records.
pub fn entry_count(db: &Connection) -> Result<usize> {
    let count: i64 = db.query_row("SELECT COUNT(*) FROM agent_queue", [], |row| row.get(0))?;
    Ok(usize::try_from(count)?)
}

#[cfg(test)]
mod tests;
