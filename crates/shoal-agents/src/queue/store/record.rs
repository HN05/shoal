use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::state::{QueueKind, QueueState};
use shoal_protocol::time::UnixTime;
use shoal_store::agent_queue::{AgentQueueKind, AgentQueueWriter, EntryState, StoredQueueEntry};
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::transitions::Transition;
use shoal_store::{Key, State, Write, kind_ids};

use super::plans::{StoredSource, StoredStart};
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    pub QueuedEntryKind(StoredQueuedEntry) kind queue_entries {
        const REFERENCES: &'static [Reference<StoredQueuedEntry>] = &[ENTRY];

        fn key(queued: &StoredQueuedEntry) -> Key {
            Key::new(queued.entry_id.as_str())
        }

        fn affects(state: &State, queued: &StoredQueuedEntry) -> Vec<Affected> {
            crate::queue::store::affected_by_entry(state, &queued.entry_id)
        }
    }
    schema = crate::SCHEMA;
    writer = QueuedWriter;
    samples = tests::samples();
}

const ENTRY: Reference<StoredQueuedEntry> = Reference::kind::<AgentQueueKind>(
    "entry",
    |queued| Some(Key::new(queued.entry_id.as_str())),
    OnRemove::Cascade,
);

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredQueuedEntry {
    pub entry_id: QueueEntryId,
    pub queued: StoredQueued,
}

/// Keyed by kind, so a plan or an environment the kind does not take cannot be
/// recorded.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StoredQueued {
    Launch(Box<LaunchEntry>),
    Restore(RestoreEntry),
    Job(JobEntry),
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct LaunchEntry {
    pub entry: StoredEntry,
    pub plan: StoredStart,
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub narrowing: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignment_blockers: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issue_labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<StoredSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct RestoreEntry {
    pub entry: StoredEntry,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct JobEntry {
    pub entry: StoredEntry,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredEntry {
    pub name: SpaceName,
    pub agent: Agent,
    pub created_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_at_once: bool,
    /// A caller asked for that, rather than the hub's pool, whose claim held a
    /// slot for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked_at_once: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<EndCause>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub between_turns: bool,
}

impl StoredEntry {
    pub fn new(name: SpaceName, agent: Agent, at: UnixTime) -> Self {
        Self {
            name,
            agent,
            created_at: at,
            mode: None,
            issue_title: None,
            seen_at: None,
            starts_at_once: false,
            asked_at_once: false,
            cause: None,
            between_turns: false,
        }
    }
}

impl LaunchEntry {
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

    pub fn env(&self) -> Option<&BTreeMap<String, String>> {
        match self {
            Self::Launch(launch) => Some(&launch.env),
            Self::Restore(restore) => restore.env.as_ref(),
            Self::Job(_) => None,
        }
    }

    pub fn automatic(&self) -> bool {
        matches!(self, Self::Restore(restore) if restore.automatic)
    }

    pub fn requested_model(&self) -> Option<&str> {
        match self {
            Self::Launch(launch) => launch.plan.model(),
            Self::Restore(_) | Self::Job(_) => None,
        }
    }

    pub fn priority(&self) -> Option<Priority> {
        match self {
            Self::Launch(launch) => launch.priority,
            Self::Restore(_) | Self::Job(_) => None,
        }
    }

    pub fn launch(&self) -> Option<&LaunchEntry> {
        match self {
            Self::Launch(launch) => Some(launch),
            Self::Restore(_) | Self::Job(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Entry<'s> {
    pub core: &'s StoredQueueEntry,
    pub queued: &'s StoredQueued,
}

impl Entry<'_> {
    pub fn id(&self) -> &QueueEntryId {
        &self.core.id
    }

    pub fn kind(&self) -> QueueKind {
        self.core.kind()
    }

    pub fn state(&self) -> QueueState {
        self.core.state.into()
    }

    pub fn space(&self) -> Option<&SpaceId> {
        self.core.space_id.as_ref()
    }
}

pub fn entry<'s>(state: &'s State, id: &QueueEntryId) -> Option<Entry<'s>> {
    joined(state, shoal_store::agent_queue::get(state, id)?)
}

pub fn entries(state: &State) -> Vec<Entry<'_>> {
    joined_all(state, shoal_store::agent_queue::all(state))
}

pub fn jobs(state: &State) -> Vec<Entry<'_>> {
    let mut rows = shoal_store::agent_queue::all(state);
    rows.retain(|row| row.kind() == QueueKind::Job);
    joined_all(state, rows)
}

pub fn of_space<'s>(state: &'s State, space: &SpaceId) -> Vec<Entry<'s>> {
    joined_all(state, shoal_store::agent_queue::of_space(state, space))
}

fn joined_all<'s>(state: &'s State, rows: Vec<&'s StoredQueueEntry>) -> Vec<Entry<'s>> {
    (rows.into_iter())
        .filter_map(|row| joined(state, row))
        .collect()
}

fn joined<'s>(state: &'s State, row: &'s StoredQueueEntry) -> Option<Entry<'s>> {
    let queued = get(state, &row.id)?;
    Some(Entry { core: row, queued })
}

pub fn planned(record: StoredEntry) -> super::PlannedFields {
    super::PlannedFields {
        agent: record.agent,
        mode: record.mode,
        issue_title: record.issue_title,
    }
}

pub fn get<'s>(state: &'s State, id: &QueueEntryId) -> Option<&'s StoredQueued> {
    let queued = state.get::<QueuedEntryKind>(&Key::new(id.as_str()))?;
    Some(&queued.queued)
}

pub fn next_number(tx: &Write<'_>) -> i64 {
    kind_ids::next(tx, &AgentQueueWriter::new())
}

pub fn last_number(state: &State) -> i64 {
    kind_ids::last::<AgentQueueKind>(state)
}

pub fn insert(tx: &Write<'_>, row: StoredQueueEntry, queued: StoredQueued) {
    let entry_id = row.id.clone();
    tx.put(&AgentQueueWriter::new(), row);
    put(tx, &entry_id, queued);
}

fn put(tx: &Write<'_>, id: &QueueEntryId, queued: StoredQueued) {
    let entry_id = id.clone();
    tx.put(&QueuedWriter::new(), StoredQueuedEntry { entry_id, queued });
}

pub fn update_row(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut StoredQueueEntry),
) -> bool {
    let Some(mut row) = shoal_store::agent_queue::get(&tx.state(), id).cloned() else {
        return false;
    };
    change(&mut row);
    tx.put(&AgentQueueWriter::new(), row);
    true
}

pub fn transition(
    tx: &Write<'_>,
    id: &QueueEntryId,
    from: &[EntryState],
    to: EntryState,
) -> Transition<EntryState> {
    let Some(row) = shoal_store::agent_queue::get(&tx.state(), id).cloned() else {
        return Transition::Gone;
    };
    if !from.contains(&row.state) {
        return Transition::Stale(row.state);
    }
    if row.state != to {
        tx.put(
            &AgentQueueWriter::new(),
            StoredQueueEntry { state: to, ..row },
        );
    }
    Transition::Moved
}

pub fn remove(tx: &Write<'_>, id: &QueueEntryId) -> Option<StoredQueueEntry> {
    let row = shoal_store::agent_queue::get(&tx.state(), id).cloned()?;
    tx.remove(&AgentQueueWriter::new(), &Key::new(id.as_str()));
    Some(row)
}

pub fn update_queued(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut StoredQueued),
) -> Result<bool> {
    let Some(mut queued) = get(&tx.state(), id).cloned() else {
        return Ok(false);
    };
    let kind = queued.kind();
    change(&mut queued);
    ensure!(queued.kind() == kind, "a queue entry keeps its kind");
    put(tx, id, queued);
    Ok(true)
}

pub fn update(
    tx: &Write<'_>,
    id: &QueueEntryId,
    change: impl FnOnce(&mut StoredEntry),
) -> Result<bool> {
    update_queued(tx, id, |queued| change(queued.entry_mut()))
}

#[cfg(test)]
mod tests;
