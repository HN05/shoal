use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    code::{CodeAt, CodeState},
    edits::EditAuthor,
};
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};

use super::index::{Indexed, thread_key};
use crate::edits::destination::EditThread;
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    pub(crate) StateKind(StoredState) kind edit_states {
        const REFERENCES: &'static [Reference<StoredState>] = &[Reference::kind_cleared::<shoal_store::thread_numbers::ThreadNumberKind>(
            "thread",
            |state| state.thread_id.as_ref().and_then(EditThread::local).map(thread_key),
            |state| StoredState {
                thread_id: None,
                ..state.clone()
            },
        )];
        const INDEXES: &'static [Index<StoredState>] = &[BY_SPACE, BY_THREAD];

        fn key(state: &StoredState) -> Key {
            key(&state.space_id, state.number)
        }

        fn space(state: &StoredState) -> Option<SpaceId> {
            Some(state.space_id.clone())
        }

        fn affects(state: &State, edit: &StoredState) -> Vec<Affected> {
            let mut affected = super::posts::affected_by_edit(state, &edit.space_id, edit.number);
            affected.extend(edit.thread_id.as_ref().and_then(EditThread::local).map(Affected::Thread));
            affected
        }
    }
    schema = crate::SCHEMA;
    writer = StateWriter;
    samples = tests::samples();
}

const BY_SPACE: Index<StoredState> = Index {
    name: "by_space",
    key: |state| Some(Key::new(state.space_id.as_str())),
};

const BY_THREAD: Index<StoredState> = Index {
    name: "by_thread",
    key: |state| {
        state
            .thread_id
            .as_ref()
            .and_then(EditThread::local)
            .map(thread_key)
    },
};

fn key(space: &SpaceId, number: u32) -> Key {
    Key::of(&[space.as_str(), &number.to_string()])
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredState {
    space_id: SpaceId,
    number: u32,
    /// Kept while the thread lasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thread_id: Option<EditThread>,
    author: EditAuthor,
    latest: CodeAt,
    state: CodeState,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Stated {
    pub thread: Option<EditThread>,
    pub author: EditAuthor,
    pub latest: CodeAt,
    pub state: CodeState,
}

impl StoredState {
    fn stated(&self) -> Stated {
        Stated {
            thread: self.thread_id.clone(),
            author: self.author,
            latest: self.latest.clone(),
            state: self.state,
        }
    }
}

pub(super) fn of_entry(state: &State, indexed: &Indexed) -> HashMap<u32, Stated> {
    (state.find::<StateKind>(&BY_SPACE, &Key::new(indexed.space.as_str())))
        .filter(|stored| (indexed.first..=indexed.last).contains(&stored.number))
        .map(|stored| (stored.number, stored.stated()))
        .collect()
}

pub(super) fn moved_into(state: &State, thread: i64) -> Vec<(SpaceId, u32)> {
    (state.find::<StateKind>(&BY_THREAD, &thread_key(thread)))
        .map(|stored| (stored.space_id.clone(), stored.number))
        .collect()
}

pub(super) fn any_in_thread(state: &State, indexed: &Indexed) -> bool {
    of_entry(state, indexed)
        .values()
        .any(|stated| matches!(stated.thread, Some(EditThread::Local(_))))
}

pub(super) fn blobs_of_space(state: &State, space: &SpaceId) -> Vec<String> {
    (state.find::<StateKind>(&BY_SPACE, &Key::new(space.as_str())))
        .filter_map(|stored| stored.latest.blob.clone())
        .collect()
}

pub(super) fn write(tx: &Write<'_>, space: &SpaceId, number: u32, stated: Stated) {
    let Stated {
        thread,
        author,
        latest,
        state,
    } = stated;
    let stored = StoredState {
        space_id: space.clone(),
        number,
        thread_id: thread,
        author,
        latest,
        state,
    };
    tx.put(&StateWriter::new(), stored);
}

pub(super) fn delete_of(tx: &Write<'_>, indexed: &Indexed) {
    let state = tx.state();
    for number in of_entry(&state, indexed).into_keys() {
        tx.remove(&StateWriter::new(), &key(&indexed.space, number));
    }
}

#[cfg(test)]
mod tests;
