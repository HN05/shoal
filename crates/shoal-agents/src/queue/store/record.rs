//! What a queue entry keeps in the agents schema: one record of the start it
//! makes, a variant for each kind of entry, keyed on core's row, which keeps
//! only what core's reads name.
use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::agent::Agent;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::state::QueueKind;
use shoal_protocol::time::UnixTime;
use shoal_store::Write;
use shoal_store::records::Json;

use super::plans::{StoredSource, StoredStart};

shoal_store::stored_record! {
    /// The start a queue entry makes, by its kind.
    pub QueuedRecord(StoredQueued) in queue_entries.record;
    schema = crate::SCHEMA;
    samples = tests::queued();
}

/// What a queue entry keeps in its record, by its kind, so a plan or an
/// environment the kind does not take cannot be recorded.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StoredQueued {
    Launch(Box<LaunchEntry>),
    Restore(RestoreEntry),
    Job(JobEntry),
}

/// What a launch's entry keeps.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct LaunchEntry {
    pub entry: StoredEntry,
    pub plan: StoredStart,
    /// The variables the launch's caller ran with, which its agent starts
    /// with.
    pub env: BTreeMap<String, String>,
    /// Each key its `--permission` narrowing sets, with its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub narrowing: BTreeMap<String, String>,
    /// The labels of the issue it works on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issue_labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<StoredSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
}

/// What a restore's entry keeps.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct RestoreEntry {
    pub entry: StoredEntry,
    /// The variables the daemon starts the restored agent with; none while a
    /// waiting wrapper carries the restore out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    /// Whether Shoal queued it on its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    /// Whether the user asked for it with their own `shoal resume` or
    /// attach, so it starts ahead of the builds that wait for memory.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_user: bool,
}

/// What a CI job's entry keeps.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobEntry {
    pub entry: StoredEntry,
}

/// What every queue entry keeps, whatever its kind.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredEntry {
    /// The name of the space it starts in.
    pub name: SpaceName,
    pub agent: Agent,
    /// When it joined the queue.
    pub created_at: UnixTime,
    /// The mode a launch's agent starts in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_title: Option<String>,
    /// When its start was last asked for or seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<UnixTime>,
    /// Whether it starts once its preparation ends, whatever the queue
    /// holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_at_once: bool,
    /// Why Shoal stopped the agent a restore it queued on its own brings
    /// back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<EndCause>,
    /// Whether that agent stopped idle between turns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub between_turns: bool,
}

impl StoredEntry {
    /// The record of an entry named `name` that starts `agent`, which
    /// joined the queue `at`.
    pub fn new(name: SpaceName, agent: Agent, at: UnixTime) -> Self {
        Self {
            name,
            agent,
            created_at: at,
            mode: None,
            issue_title: None,
            seen_at: None,
            starts_at_once: false,
            cause: None,
            between_turns: false,
        }
    }
}

impl LaunchEntry {
    /// What the launch plans.
    pub fn planned(self) -> super::Planned {
        super::Planned {
            fields: planned(self.entry),
            plan: self.plan,
            narrowing: self.narrowing,
            issue_labels: self.issue_labels,
            source: self.source,
        }
    }
}

impl StoredQueued {
    /// The kind of entry it records.
    pub fn kind(&self) -> QueueKind {
        match self {
            Self::Launch(_) => QueueKind::Launch,
            Self::Restore(_) => QueueKind::Restore,
            Self::Job(_) => QueueKind::Job,
        }
    }

    pub fn entry(&self) -> &StoredEntry {
        match self {
            Self::Launch(launch) => &launch.entry,
            Self::Restore(restore) => &restore.entry,
            Self::Job(job) => &job.entry,
        }
    }

    pub fn entry_mut(&mut self) -> &mut StoredEntry {
        match self {
            Self::Launch(launch) => &mut launch.entry,
            Self::Restore(restore) => &mut restore.entry,
            Self::Job(job) => &mut job.entry,
        }
    }

    pub fn into_entry(self) -> StoredEntry {
        match self {
            Self::Launch(launch) => launch.entry,
            Self::Restore(restore) => restore.entry,
            Self::Job(job) => job.entry,
        }
    }

    /// The variables the daemon starts its agent with: a launch's, and a
    /// restore's the daemon starts.
    pub fn env(&self) -> Option<&BTreeMap<String, String>> {
        match self {
            Self::Launch(launch) => Some(&launch.env),
            Self::Restore(restore) => restore.env.as_ref(),
            Self::Job(_) => None,
        }
    }

    /// Whether it is a restore Shoal queued on its own.
    pub fn automatic(&self) -> bool {
        matches!(self, Self::Restore(restore) if restore.automatic)
    }

    /// Whether the user asked for the restore it records.
    pub fn by_user(&self) -> bool {
        matches!(self, Self::Restore(restore) if restore.by_user)
    }

    /// The model a launch asks for over the configured one.
    pub fn requested_model(&self) -> Option<&str> {
        match self {
            Self::Launch(launch) => launch.plan.model(),
            Self::Restore(_) | Self::Job(_) => None,
        }
    }

    /// A launch's priority.
    pub fn priority(&self) -> Option<Priority> {
        match self {
            Self::Launch(launch) => launch.priority,
            Self::Restore(_) | Self::Job(_) => None,
        }
    }

    /// The launch it records.
    pub fn launch(&self) -> Option<&LaunchEntry> {
        match self {
            Self::Launch(launch) => Some(launch),
            Self::Restore(_) | Self::Job(_) => None,
        }
    }
}

/// The tables a query of entries with their records reads: core's row as
/// `q` and the record beside it as `e`.
pub const JOINED: &str = "agent_queue q JOIN queue_entries e ON e.entry_id=q.id";

/// The record `row` keeps in its column `record`.
pub fn queued(row: &Row<'_>) -> rusqlite::Result<StoredQueued> {
    Ok(row.get::<_, Json<QueuedRecord>>("record")?.into_inner())
}

/// What every entry keeps, of the record `row` keeps in its column `record`.
pub fn of(row: &Row<'_>) -> rusqlite::Result<StoredEntry> {
    Ok(queued(row)?.into_entry())
}

/// What a launch the entry `record` keeps plans.
pub fn planned(record: StoredEntry) -> super::PlannedFields {
    super::PlannedFields {
        agent: record.agent,
        mode: record.mode,
        issue_title: record.issue_title,
    }
}

/// The record of the entry `id`, while it is in the queue.
pub fn get(db: &Connection, id: &QueueEntryId) -> Result<Option<StoredQueued>> {
    Ok(db
        .query_row(
            "SELECT record FROM queue_entries WHERE entry_id=?1",
            [id],
            queued,
        )
        .optional()?)
}

/// Record `queued` for the entry `id`, which core's row of its kind keeps.
pub fn put(tx: &Write<'_>, id: &QueueEntryId, queued: &StoredQueued) -> Result<()> {
    tx.execute(
        "INSERT INTO queue_entries(entry_id,record) VALUES (?1,?2)
         ON CONFLICT(entry_id) DO UPDATE SET record=excluded.record",
        params![id, Json::<QueuedRecord>::new(queued.clone())],
    )?;
    Ok(())
}

/// Change the record of the entry `id` as `change` does, while it is in the
/// queue. Whether it is.
pub fn update_queued(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut StoredQueued),
) -> Result<bool> {
    let Some(mut queued) = get(tx, id)? else {
        return Ok(false);
    };
    let kind = queued.kind();
    change(&mut queued);
    ensure!(queued.kind() == kind, "a queue entry keeps its kind");
    put(tx, id, &queued)?;
    Ok(true)
}

/// Change what every entry keeps of the entry `id` as `change` does, while
/// it is in the queue. Whether it is.
pub fn update(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut StoredEntry),
) -> Result<bool> {
    update_queued(tx, id, |queued| change(queued.entry_mut()))
}

#[cfg(test)]
mod tests;
