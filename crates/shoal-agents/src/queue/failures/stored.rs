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

const REPOSITORY: Reference<StoredFailedLaunch> = Reference::kind::<RepositoryKind>(
    "repository",
    |failed| (failed.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

const BY_SPACE: Index<StoredFailedLaunch> = Index {
    name: "by_space",
    key: |failed| Some(Key::new(failed.space_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredFailedLaunch {
    pub id: QueueEntryId,
    pub space_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issue_labels: Vec<String>,
    pub plan: StoredStart,
    pub env: BTreeMap<String, String>,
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

pub(crate) fn put(tx: &Write<'_>, failed: StoredFailedLaunch) {
    if let Some(earlier) = of_space(&tx.state(), &failed.space_id) {
        tx.remove(&FailedLaunchWriter::new(), &Key::new(earlier.id.as_str()));
    }
    tx.put(&FailedLaunchWriter::new(), failed);
}

pub(crate) fn get<'s>(state: &'s State, id: &QueueEntryId) -> Option<&'s StoredFailedLaunch> {
    state.get::<FailedLaunchKind>(&Key::new(id.as_str()))
}

pub(crate) fn of_space<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredFailedLaunch> {
    let mut failed = state.find::<FailedLaunchKind>(&BY_SPACE, &Key::new(id.as_str()));
    failed.next()
}

pub(crate) fn all(state: &State) -> impl Iterator<Item = &StoredFailedLaunch> {
    state.all::<FailedLaunchKind>()
}

pub(crate) fn forget(tx: &Write<'_>, id: &QueueEntryId) -> bool {
    let known = get(&tx.state(), id).is_some();
    tx.remove(&FailedLaunchWriter::new(), &Key::new(id.as_str()));
    known
}

#[cfg(test)]
pub(crate) mod tests;
