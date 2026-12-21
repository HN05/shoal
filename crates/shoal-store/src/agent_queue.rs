//! Core keeps the agent queue since the tree's walks read its restores.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::QueuedJob;
use shoal_protocol::state::{QueueKind, QueueState};

use crate::jobs::StoredJob;
use crate::kinds::{Index, Lifecycle, OnRemove, Reference};
use crate::repositories::RepositoryKind;
use crate::space_records::SpaceKind;
use crate::{Key, State};

crate::stored_record! {
    /// Numbered in the order it joined the queue.
    pub AgentQueueKind(StoredQueueEntry) kind agent_queue {
        const REFERENCES: &'static [Reference<StoredQueueEntry>] = &[SPACE, SCOPE, REPOSITORY];
        const UNIQUE: &'static [Index<StoredQueueEntry>] = &[BY_EXECUTION, BY_JOB_HANDLE];
        const INDEXES: &'static [Index<StoredQueueEntry>] = &[BY_SPACE, BY_REPOSITORY];
        const LIFECYCLE: Option<Lifecycle<StoredQueueEntry>> = Some(Lifecycle {
            field: "state",
            state: |entry| entry.state.as_str(),
            moves: &[
                (EntryState::Queued.as_str(), EntryState::Starting.as_str()),
                (EntryState::Starting.as_str(), EntryState::Queued.as_str()),
            ],
        });

        fn key(entry: &StoredQueueEntry) -> Key {
            Key::new(entry.id.as_str())
        }

        fn space(entry: &StoredQueueEntry) -> Option<SpaceId> {
            entry.space_id.clone().or_else(|| entry.scope_space_id.clone())
        }
    }
    schema = crate::CORE;
    writer = pub AgentQueueWriter;
    samples = tests::samples();
}

const SPACE: Reference<StoredQueueEntry> = Reference::kind::<SpaceKind>(
    "space",
    |entry| (entry.space_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

/// A launch without a space yet goes with the space it is scoped to.
const SCOPE: Reference<StoredQueueEntry> = Reference::kind::<SpaceKind>(
    "scope",
    |entry| (entry.launch_scope()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

const REPOSITORY: Reference<StoredQueueEntry> = Reference::kind::<RepositoryKind>(
    "repository",
    |entry| (entry.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

/// An execution has one restore.
const BY_EXECUTION: Index<StoredQueueEntry> = Index {
    name: "by_execution",
    key: |entry| (entry.execution()).map(|id| Key::new(id.as_str())),
};

/// A repository queues each attempt of a job once.
const BY_JOB_HANDLE: Index<StoredQueueEntry> = Index {
    name: "by_job_handle",
    key: |entry| match &entry.starts {
        Starts::Job { handle, .. } => {
            let repository = entry.repository_id.as_ref().map_or("", |id| id.as_str());
            Some(Key::of(&[repository, handle]))
        }
        Starts::Launch | Starts::Restore { .. } => None,
    },
};

const BY_SPACE: Index<StoredQueueEntry> = Index {
    name: "by_space",
    key: |entry| (entry.space_id.as_ref()).map(|id| Key::new(id.as_str())),
};

const BY_REPOSITORY: Index<StoredQueueEntry> = Index {
    name: "by_repository",
    key: |entry| (entry.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
};

/// What core reads of an entry.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub struct StoredQueueEntry {
    pub id: QueueEntryId,
    pub number: i64,
    pub state: EntryState,
    #[serde(flatten)]
    pub starts: Starts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    /// A restore always names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<SpaceId>,
    /// The space whose scoped process queued it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_space_id: Option<SpaceId>,
}

/// A launch whose start failed leaves the queue for its space's failed
/// launch, so an entry is never failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryState {
    /// Waiting for admission.
    Queued,
    /// Admitted, while its start runs.
    Starting,
}

impl EntryState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Starting => "starting",
        }
    }
}

impl From<EntryState> for QueueState {
    fn from(state: EntryState) -> Self {
        match state {
            EntryState::Queued => Self::Queued,
            EntryState::Starting => Self::Starting,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Starts {
    Launch,
    Restore {
        execution_id: ExecutionId,
    },
    /// Its handle tells one attempt from another.
    Job {
        job: Box<StoredJob>,
        handle: String,
    },
}

impl Starts {
    pub fn job(job: &QueuedJob) -> Self {
        Self::Job {
            job: Box::new(StoredJob::of(job)),
            handle: job.job.handle.clone(),
        }
    }
}

impl StoredQueueEntry {
    pub fn kind(&self) -> QueueKind {
        match self.starts {
            Starts::Launch => QueueKind::Launch,
            Starts::Restore { .. } => QueueKind::Restore,
            Starts::Job { .. } => QueueKind::Job,
        }
    }

    pub fn execution(&self) -> Option<&ExecutionId> {
        match &self.starts {
            Starts::Restore { execution_id } => Some(execution_id),
            Starts::Launch | Starts::Job { .. } => None,
        }
    }

    pub fn launch_scope(&self) -> Option<&SpaceId> {
        match self.space_id {
            Some(_) => None,
            None => self.scope_space_id.as_ref(),
        }
    }

    pub fn queued_job(&self) -> Option<QueuedJob> {
        match &self.starts {
            Starts::Job { job, handle } => Some(job.as_ref().clone().into_job(handle.clone())),
            Starts::Launch | Starts::Restore { .. } => None,
        }
    }
}

pub fn get<'s>(state: &'s State, id: &QueueEntryId) -> Option<&'s StoredQueueEntry> {
    state.get::<AgentQueueKind>(&Key::new(id.as_str()))
}

pub fn launch_space(state: &State, id: &str) -> Option<SpaceId> {
    let launch = get(state, &QueueEntryId::from(id.to_owned()))?;
    (launch.kind() == QueueKind::Launch)
        .then(|| launch.space_id.clone())
        .flatten()
}

/// In the order they joined the queue.
pub fn all(state: &State) -> Vec<&StoredQueueEntry> {
    in_order(state.all::<AgentQueueKind>())
}

/// In the order they joined.
pub fn of_space<'s>(state: &'s State, id: &SpaceId) -> Vec<&'s StoredQueueEntry> {
    in_order(state.find::<AgentQueueKind>(&BY_SPACE, &Key::new(id.as_str())))
}

/// In the order they joined.
pub fn of_repository<'s>(state: &'s State, id: &RepositoryId) -> Vec<&'s StoredQueueEntry> {
    in_order(state.find::<AgentQueueKind>(&BY_REPOSITORY, &Key::new(id.as_str())))
}

pub fn of_execution<'s>(state: &'s State, id: &ExecutionId) -> Option<&'s StoredQueueEntry> {
    let key = Key::new(id.as_str());
    state.find::<AgentQueueKind>(&BY_EXECUTION, &key).next()
}

pub fn restore_spaces(state: &State) -> impl Iterator<Item = &SpaceId> {
    (state.all::<AgentQueueKind>())
        .filter(|entry| entry.kind() == QueueKind::Restore)
        .filter_map(|entry| entry.space_id.as_ref())
}

fn in_order<'s>(entries: impl Iterator<Item = &'s StoredQueueEntry>) -> Vec<&'s StoredQueueEntry> {
    let mut entries: Vec<_> = entries.collect();
    entries.sort_by_key(|entry| entry.number);
    entries
}

#[cfg(test)]
pub(crate) mod tests;
