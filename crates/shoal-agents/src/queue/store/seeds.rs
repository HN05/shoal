use anyhow::{Context, Result, bail};
use shoal_ids::{
    execution_ids::ExecutionId, queue_entry_ids::QueueEntryId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::model::QueuedJob;
use shoal_protocol::state::QueueKind;
use shoal_protocol::time::UnixTime;
use shoal_store::agent_queue::{EntryState, Starts, StoredQueueEntry};
use shoal_store::{State, Write};

use std::collections::BTreeMap;

use super::record::{self, Entry, JobEntry, LaunchEntry, RestoreEntry, StoredEntry, StoredQueued};

pub struct QueueEntry {
    pub id: QueueEntryId,
    pub kind: QueueKind,
    pub state: EntryState,
    pub repository: Option<RepositoryId>,
    pub space: Option<SpaceId>,
    pub execution: Option<ExecutionId>,
    pub name: String,
    pub job: Option<QueuedJob>,
    pub automatic: bool,
    pub created_at: UnixTime,
}

impl QueueEntry {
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

pub fn queue_entry(tx: &Write<'_>, entry: &QueueEntry) -> Result<()> {
    let queued = queued(entry)?;
    queue_entry_as(tx, entry, queued)
}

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
            assignment_blockers: Vec::new(),
            issue_labels: Vec::new(),
            source: None,
            priority: None,
        })),
        QueueKind::Restore => StoredQueued::Restore(RestoreEntry {
            entry: claude(),
            env: None,
            automatic: entry.automatic,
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
            Starts::job(job)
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

pub fn queue_entry_with(
    tx: &Write<'_>,
    entry: &QueueEntry,
    record: serde_json::Value,
) -> Result<()> {
    let queued: StoredQueued = serde_json::from_value(record)?;
    anyhow::ensure!(queued.kind() == entry.kind, "the record is of another kind");
    queue_entry_as(tx, entry, queued)
}

pub fn chat_launches<T>(
    state: &State,
    mut read: impl FnMut(Entry<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut launches = Vec::new();
    for entry in record::entries(state) {
        if entry.kind() == QueueKind::Launch
            && let Some(space) = entry.space()
            && shoal_store::spaces::lacks_worktree(state, space)
        {
            launches.push(read(entry)?);
        }
    }
    Ok(launches)
}

pub fn entry<T>(state: &State, id: &str, read: impl FnOnce(Entry<'_>) -> T) -> Result<T> {
    let entry = record::entry(state, &id.into()).with_context(|| format!("no entry {id}"))?;
    Ok(read(entry))
}

pub fn entry_count(state: &State) -> usize {
    record::entries(state).len()
}

#[cfg(test)]
mod tests;
