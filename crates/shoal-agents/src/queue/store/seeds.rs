//! The queue entries tests record, and the entries they read where the
//! queue offers no operation that reads them.
use anyhow::{Context, Result, bail};
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::model::QueuedJob;
use shoal_protocol::state::QueueKind;
use shoal_protocol::time::UnixTime;
use shoal_store::agent_queue::{EntryState, Starts, StoredQueueEntry};
use shoal_store::jobs::StoredJob;
use shoal_store::{Read, State, Write};

use std::collections::BTreeMap;

use super::record::{self, Entry, JobEntry, LaunchEntry, RestoreEntry, StoredEntry, StoredQueued};

/// An entry of the agent queue a test records.
pub struct QueueEntry {
    pub id: QueueEntryId,
    pub kind: QueueKind,
    pub state: EntryState,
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
    pub fn new(id: &str, kind: QueueKind, state: EntryState) -> Self {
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
pub fn queue_entry(tx: &Write<'_>, entry: &QueueEntry) -> Result<()> {
    let queued = queued(entry)?;
    queue_entry_as(tx, entry, queued)
}

/// What [`queue_entry`] records `entry` to start.
fn queued(entry: &QueueEntry) -> Result<StoredQueued> {
    let claude = || {
        StoredEntry::new(
            entry.name.as_str().into(),
            "claude".into(),
            entry.created_at,
        )
    };
    Ok(match entry.kind {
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
    })
}

/// Record `entry`, which starts as `queued` says.
fn queue_entry_as(tx: &Write<'_>, entry: &QueueEntry, queued: StoredQueued) -> Result<()> {
    let starts = match entry.kind {
        QueueKind::Launch => Starts::Launch,
        QueueKind::Restore => Starts::Restore {
            execution_id: entry
                .execution
                .clone()
                .context("a restore names its execution")?,
        },
        QueueKind::Job => {
            let job = entry.job.as_ref().context("a job's entry names its job")?;
            Starts::Job {
                job: StoredJob::of(job),
                handle: job.job.handle.clone(),
            }
        }
        QueueKind::Command | QueueKind::SeedBuild => bail!("the queue keeps these in memory"),
    };
    let row = StoredQueueEntry {
        id: entry.id.clone(),
        number: record::next_number(tx),
        state: entry.state,
        starts,
        repository_id: entry.repository.clone(),
        space_id: entry.space.clone(),
        scope_space_id: None,
    };
    record::insert(tx, row, queued);
    Ok(())
}

/// Record `entry` with `record`, the JSON of its record, in place of the
/// one [`queue_entry`] gives it.
pub fn queue_entry_with(
    tx: &Write<'_>,
    entry: &QueueEntry,
    record: serde_json::Value,
) -> Result<()> {
    let queued: StoredQueued = serde_json::from_value(record)?;
    anyhow::ensure!(queued.kind() == entry.kind, "the record is of another kind");
    queue_entry_as(tx, entry, queued)
}

/// What `read` reads of each launch queued in a chat, oldest first, while
/// it waits or starts.
pub fn chat_launches<T>(
    db: &Read<'_>,
    mut read: impl FnMut(Entry<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut launches = Vec::new();
    for entry in record::entries(db.state()) {
        if entry.kind() == QueueKind::Launch
            && let Some(space) = entry.space()
            && shoal_store::spaces::is_chat(db.state(), space)
        {
            launches.push(read(entry)?);
        }
    }
    Ok(launches)
}

/// What `read` reads of the queue entry `id`, while it waits or starts.
pub fn entry<T>(state: &State, id: &str, read: impl FnOnce(Entry<'_>) -> T) -> Result<T> {
    let entry = record::entry(state, &id.into()).with_context(|| format!("no entry {id}"))?;
    Ok(read(entry))
}

/// How many entries the queue records.
pub fn entry_count(state: &State) -> usize {
    record::entries(state).len()
}

#[cfg(test)]
mod tests;
