//! What a queue entry keeps in the agents schema: a record of the start it
//! makes, a variant for each kind of entry, beside core's record of the
//! entry, which keeps only what core's reads name.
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
    /// The start a queue entry makes, by its kind, which goes with core's
    /// record of the entry.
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

/// The start goes with its entry.
const ENTRY: Reference<StoredQueuedEntry> = Reference::kind::<AgentQueueKind>(
    "entry",
    |queued| Some(Key::new(queued.entry_id.as_str())),
    OnRemove::Cascade,
);

/// The start the entry `entry_id` makes.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredQueuedEntry {
    pub entry_id: QueueEntryId,
    pub queued: StoredQueued,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignment_blockers: Vec<Vec<String>>,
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
    /// Whether a caller asked for that, rather than the hub's pool, whose
    /// claim held a slot for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked_at_once: bool,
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
            asked_at_once: false,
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

/// An entry of the queue: core's record of it with the start it makes.
#[derive(Clone, Copy)]
pub struct Entry<'s> {
    /// Core's record of the entry.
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

    /// The space it starts in.
    pub fn space(&self) -> Option<&SpaceId> {
        self.core.space_id.as_ref()
    }
}

/// The entry `id`, while it is in the queue.
pub fn entry<'s>(state: &'s State, id: &QueueEntryId) -> Option<Entry<'s>> {
    joined(state, shoal_store::agent_queue::get(state, id)?)
}

/// Every entry of the queue, in the order they joined it.
pub fn entries(state: &State) -> Vec<Entry<'_>> {
    joined_all(state, shoal_store::agent_queue::all(state))
}

/// The entries of CI jobs, in the order they joined the queue.
pub fn jobs(state: &State) -> Vec<Entry<'_>> {
    let mut rows = shoal_store::agent_queue::all(state);
    rows.retain(|row| row.kind() == QueueKind::Job);
    joined_all(state, rows)
}

/// The entries that start in `space`, in the order they joined the queue.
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

/// What a launch the entry `record` keeps plans.
pub fn planned(record: StoredEntry) -> super::PlannedFields {
    super::PlannedFields {
        agent: record.agent,
        mode: record.mode,
        issue_title: record.issue_title,
    }
}

/// The record of the entry `id`, while it is in the queue.
pub fn get<'s>(state: &'s State, id: &QueueEntryId) -> Option<&'s StoredQueued> {
    let queued = state.get::<QueuedEntryKind>(&Key::new(id.as_str()))?;
    Some(&queued.queued)
}

/// The number the next entry joins the queue with.
pub fn next_number(tx: &Write<'_>) -> i64 {
    kind_ids::next(tx, &AgentQueueWriter::new())
}

/// The number of the newest entry, even one that has left: every entry
/// queued later has a greater one.
pub fn last_number(state: &State) -> i64 {
    kind_ids::last::<AgentQueueKind>(state)
}

/// The number of the newest entry in the queue that joined it at or before
/// `at`, so work that arrived then waits behind it and ahead of every later
/// entry; 0, ahead of every entry, where none did.
pub fn number_at(state: &State, at: UnixTime) -> i64 {
    (entries(state).iter())
        .filter(|entry| entry.queued.entry().created_at <= at)
        .map(|entry| entry.core.number)
        .max()
        .unwrap_or(0)
}

/// Record the entry `row`, which starts as `queued` says.
pub fn insert(tx: &Write<'_>, row: StoredQueueEntry, queued: StoredQueued) {
    let entry_id = row.id.clone();
    tx.put(&AgentQueueWriter::new(), row);
    put(tx, &entry_id, queued);
}

/// Record `queued` for the entry `id`, which core's record of it keeps.
fn put(tx: &Write<'_>, id: &QueueEntryId, queued: StoredQueued) {
    let entry_id = id.clone();
    tx.put(&QueuedWriter::new(), StoredQueuedEntry { entry_id, queued });
}

/// Change core's record of the entry `id` as `change` does, while it is in
/// the queue. Whether it is.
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

/// Move the entry `id` to `to` while it is in one of the states `from`.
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

/// Take the entry `id` out of the queue, with the start it makes and what
/// blocks it. The entry it was, if it was in the queue.
pub fn remove(tx: &Write<'_>, id: &QueueEntryId) -> Option<StoredQueueEntry> {
    let row = shoal_store::agent_queue::get(&tx.state(), id).cloned()?;
    tx.remove(&AgentQueueWriter::new(), &Key::new(id.as_str()));
    Some(row)
}

/// Change the record of the entry `id` as `change` does, while it is in the
/// queue. Whether it is.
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
