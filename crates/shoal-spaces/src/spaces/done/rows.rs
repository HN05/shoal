use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::model::HandedBack;
use shoal_refs::CommitId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};
use std::collections::{HashMap, HashSet};

use crate::model::{Completion, EventCause};

shoal_store::stored_record! {
    /// A space's completion, which goes with the space. Its writer
    /// journals the completion, and its removal that the space is undone.
    pub(crate) CompletionKind(StoredRow) kind space_completion {
        const REFERENCES: &'static [Reference<StoredRow>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |stored| Some(Key::new(stored.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(stored: &StoredRow) -> Key {
            Key::new(stored.space_id.as_str())
        }

        fn space(stored: &StoredRow) -> Option<SpaceId> {
            Some(stored.space_id.clone())
        }

        fn removal_event(stored: &StoredRow) -> Option<(SpaceId, SpaceEvent)> {
            Some((stored.space_id.clone(), SpaceEvent::Undone))
        }
    }
    schema = crate::SCHEMA;
    writer = CompletionWriter;
    samples = tests::samples();
}

/// A space's completion as its record keeps it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRow {
    space_id: SpaceId,
    #[serde(flatten)]
    completion: StoredCompletion,
    cause: EventCause,
    /// Why its cleanup failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl StoredRow {
    fn completion(&self) -> Completion {
        self.completion.clone().completion(self.error.clone())
    }
}

/// A completion without its cause and cleanup error, which a row and a
/// conversion keep beside it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCompletion {
    head: CommitId,
    cleanup: bool,
    integrated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    results: Vec<HandedBack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
}

impl StoredCompletion {
    /// The record of `completion`, and its cleanup error, which a column
    /// holds.
    pub(crate) fn split(completion: &Completion) -> (Self, Option<String>) {
        let Completion {
            head,
            cleanup,
            integrated,
            results,
            summary,
            error,
        } = completion.clone();
        let record = Self {
            head,
            cleanup,
            integrated,
            results,
            summary,
        };
        (record, error)
    }

    /// The completion this record keeps, with its cleanup `error`.
    pub(crate) fn completion(self, error: Option<String>) -> Completion {
        let Self {
            head,
            cleanup,
            integrated,
            results,
            summary,
        } = self;
        Completion {
            head,
            cleanup,
            integrated,
            results,
            summary,
            error,
        }
    }
}

/// The completion of each of `spaces` that has one.
pub(crate) fn read_among(state: &State, spaces: &[SpaceId]) -> HashMap<SpaceId, Completion> {
    (spaces.iter())
        .filter_map(|id| Some((id.clone(), read(state, id)?)))
        .collect()
}

pub(crate) fn read(state: &State, id: &SpaceId) -> Option<Completion> {
    stored(state, id).map(StoredRow::completion)
}

/// The completion with what caused it.
pub(crate) fn read_with_cause(state: &State, id: &SpaceId) -> Option<(Completion, EventCause)> {
    stored(state, id).map(|stored| (stored.completion(), stored.cause))
}

/// Whether the space `id` is done.
pub(crate) fn done(state: &State, id: &SpaceId) -> bool {
    stored(state, id).is_some()
}

/// The spaces that are done.
pub(crate) fn done_spaces(state: &State) -> HashSet<SpaceId> {
    (state.all::<CompletionKind>())
        .map(|stored| stored.space_id.clone())
        .collect()
}

fn stored<'s>(state: &'s State, id: &SpaceId) -> Option<&'s StoredRow> {
    state.get::<CompletionKind>(&Key::new(id.as_str()))
}

/// Replaces the space's completion, and journals it unless it replaces
/// one with a cleanup error.
pub(crate) fn write(
    tx: &Write<'_>,
    id: &SpaceId,
    completion: &Completion,
    cause: EventCause,
) -> Result<()> {
    let (completion, error) = StoredCompletion::split(completion);
    let journaled = journals(stored(&tx.state(), id).is_some(), error.as_deref());
    let space_id = id.clone();
    tx.put(
        &CompletionWriter::new(),
        StoredRow {
            space_id,
            completion,
            cause,
            error,
        },
    );
    if journaled {
        shoal_store::journal::append_caused(tx, id, SpaceEvent::Completed, Some(cause), None)?;
    }
    Ok(())
}

/// Whether writing a completion journals it: a first one always does, and
/// one that replaces another only without a cleanup error.
fn journals(replaces: bool, error: Option<&str>) -> bool {
    !replaces || error.is_none()
}

/// Record that the cleanup of the space `id`'s completion failed with
/// `error`, which journals nothing.
pub(crate) fn record_error(tx: &Write<'_>, id: &SpaceId, error: String) {
    let Some(stored) = stored(&tx.state(), id).cloned() else {
        return;
    };
    let error = Some(error);
    tx.put(&CompletionWriter::new(), StoredRow { error, ..stored });
}

/// Forget the space `id`'s completion, returning it, which journals that
/// the space is undone.
pub(crate) fn forget(tx: &Write<'_>, id: &SpaceId) -> Option<Completion> {
    let forgotten = read(&tx.state(), id);
    tx.remove(&CompletionWriter::new(), &Key::new(id.as_str()));
    forgotten
}

#[cfg(test)]
mod tests;
