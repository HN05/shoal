//! How the store keeps each failed launch: a record of the start it plans
//! with its failure, which goes with its space, or its repository's
//! record.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::priority::Priority;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use super::StoredFailure;
use crate::kind_references::{self, OfSpace};
use crate::queue::store::{StoredSource, plans::StoredStart};

shoal_store::stored_record! {
    /// A launch whose start failed, or that waits for its space's restore,
    /// which `shoal resume` queues again.
    pub(crate) FailedLaunchKind(StoredFailedLaunch) kind failed_launches {
        const REFERENCES: &'static [Reference<StoredFailedLaunch>] =
            &[kind_references::space(), REPOSITORY];
        const UNIQUE: &'static [Index<StoredFailedLaunch>] = &[BY_SPACE];

        fn key(failed: &StoredFailedLaunch) -> Key {
            Key::new(failed.id.as_str())
        }

        fn space(failed: &StoredFailedLaunch) -> Option<SpaceId> {
            Some(failed.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = FailedLaunchWriter;
    samples = tests::samples();
}

/// A failed launch goes with its repository's record.
const REPOSITORY: Reference<StoredFailedLaunch> = Reference::kind::<RepositoryKind>(
    "repository",
    |failed| (failed.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

/// A space keeps one failed launch.
const BY_SPACE: Index<StoredFailedLaunch> = Index {
    name: "by_space",
    key: |failed| Some(Key::new(failed.space_id.as_str())),
};

/// A failed launch: the entry it was, the space it starts in, the start it
/// plans and why it failed.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredFailedLaunch {
    pub id: QueueEntryId,
    pub space_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_labels: Option<Vec<String>>,
    pub plan: StoredStart,
    /// The variables its caller ran with.
    pub env: BTreeMap<String, String>,
    /// Each key its `--permission` narrowing sets, with its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub narrowing: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<StoredSource>,
    #[serde(flatten)]
    pub failure: StoredFailure,
}

impl OfSpace for StoredFailedLaunch {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// Keep `failed`, in place of the failed launch of its ID or its space.
pub(crate) fn put(tx: &Write<'_>, failed: StoredFailedLaunch) {
    if let Some(earlier) = of_space(&tx.state(), &failed.space_id) {
        tx.remove(&FailedLaunchWriter::new(), &Key::new(earlier.id.as_str()));
    }
    tx.put(&FailedLaunchWriter::new(), failed);
}

/// The failed launch `id`.
pub(crate) fn get<'s>(state: &'s State, id: &QueueEntryId) -> Option<&'s StoredFailedLaunch> {
    state.get::<FailedLaunchKind>(&Key::new(id.as_str()))
}

/// The failed launch of the space `id`.
pub(crate) fn of_space<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredFailedLaunch> {
    let mut failed = state.find::<FailedLaunchKind>(&BY_SPACE, &Key::new(id.as_str()));
    failed.next()
}

/// Every failed launch.
pub(crate) fn all(state: &State) -> impl Iterator<Item = &StoredFailedLaunch> {
    state.all::<FailedLaunchKind>()
}

/// Forget the failed launch `id`, returning whether there was one.
pub(crate) fn forget(tx: &Write<'_>, id: &QueueEntryId) -> bool {
    let known = get(&tx.state(), id).is_some();
    tx.remove(&FailedLaunchWriter::new(), &Key::new(id.as_str()));
    known
}

#[cfg(test)]
pub(crate) mod tests;
