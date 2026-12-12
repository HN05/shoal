//! The index of edit entries: each entry's space, range of edit numbers
//! and thread, so an edit is found by its number, and a thread's edits by
//! the thread, without reading the log. It also names the file versions
//! the entry's edits made, which the space's ref keeps.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::subscriptions::changes::Affected;
use shoal_protocol::time::UnixTime;
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write, log::Sequence};

shoal_store::stored_record! {
    /// An edit entry of the log as the index keeps it.
    pub(crate) EntryKind(Indexed) kind edit_entries {
        const REFERENCES: &'static [Reference<Indexed>] = &[Reference::kind_cleared::<shoal_store::thread_numbers::ThreadNumberKind>(
            "thread",
            |entry| entry.thread.map(|thread| Key::new(thread.to_string())),
            |entry| Indexed {
                thread: None,
                ..entry.clone()
            },
        )];
        const UNIQUE: &'static [Index<Indexed>] = &[BY_NUMBERS];
        const INDEXES: &'static [Index<Indexed>] = &[BY_SPACE, BY_THREAD, BY_REPOSITORY];

        fn key(entry: &Indexed) -> Key {
            key(entry.sequence)
        }

        fn space(entry: &Indexed) -> Option<SpaceId> {
            Some(entry.space.clone())
        }

        fn affects(_state: &State, entry: &Indexed) -> Vec<Affected> {
            entry.thread.map(Affected::Thread).into_iter().collect()
        }
    }
    schema = crate::SCHEMA;
    writer = EntryWriter;
    samples = tests::samples();
}

/// The entry of each space whose first edit has each number.
const BY_NUMBERS: Index<Indexed> = Index {
    name: "by_numbers",
    key: |entry| Some(Key::of(&[entry.space.as_str(), &entry.first.to_string()])),
};

/// The entries of each space.
const BY_SPACE: Index<Indexed> = Index {
    name: "by_space",
    key: |entry| Some(Key::new(entry.space.as_str())),
};

/// The entries recorded for each thread.
pub(super) const BY_THREAD: Index<Indexed> = Index {
    name: "by_thread",
    key: |entry| entry.thread.map(thread_key),
};

/// The entries of edits in each repository.
const BY_REPOSITORY: Index<Indexed> = Index {
    name: "by_repository",
    key: |entry| Some(Key::new(entry.repository.as_str())),
};

/// The key of the entry `sequence`, which sorts as the number does.
pub(super) fn key(sequence: Sequence) -> Key {
    Key::new(format!("{:020}", sequence.get()))
}

/// The key the thread whose record ID is `thread` takes in an index.
pub(super) fn thread_key(thread: i64) -> Key {
    Key::new(thread.to_string())
}

/// An entry as the index keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Indexed {
    pub sequence: Sequence,
    #[serde(rename = "space_id")]
    pub space: SpaceId,
    #[serde(rename = "repository_id")]
    pub repository: RepositoryId,
    pub first: u32,
    pub last: u32,
    /// The thread its edits were recorded for while the thread lasts.
    #[serde(rename = "thread_id", default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
    pub made_at: UnixTime,
    /// The file versions its edits made, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blobs: Vec<String>,
}

impl Indexed {
    /// How many edits it holds.
    pub(super) fn count(&self) -> u32 {
        self.last - self.first + 1
    }

    fn holds(&self, number: u32) -> bool {
        (self.first..=self.last).contains(&number)
    }
}

/// Index `indexed`.
pub(super) fn insert(tx: &Write<'_>, indexed: Indexed) {
    tx.put(&EntryWriter::new(), indexed);
}

/// The entries of the space `space`, in number order.
pub(super) fn of_space(state: &State, space: &SpaceId) -> Vec<Indexed> {
    let mut found: Vec<Indexed> = (state.find::<EntryKind>(&BY_SPACE, &Key::new(space.as_str())))
        .cloned()
        .collect();
    found.sort_by_key(|entry| entry.first);
    found
}

/// The file versions the entries of the space `space` made.
pub(super) fn blobs_of_space(state: &State, space: &SpaceId) -> Vec<String> {
    (state.find::<EntryKind>(&BY_SPACE, &Key::new(space.as_str())))
        .flat_map(|entry| entry.blobs.iter().cloned())
        .collect()
}

/// The entry that holds the edit `number` of the space `space`.
pub(super) fn holding(state: &State, space: &SpaceId, number: u32) -> Option<Indexed> {
    (state.find::<EntryKind>(&BY_SPACE, &Key::new(space.as_str())))
        .find(|entry| entry.holds(number))
        .cloned()
}

/// The newest entries of the space `space` that hold its latest `edits`
/// edits, newest first.
pub(super) fn newest(state: &State, space: &SpaceId, edits: u32) -> Vec<Indexed> {
    let (mut found, mut held) = (Vec::new(), 0);
    for entry in of_space(state, space).into_iter().rev() {
        if held >= edits {
            break;
        }
        held += entry.count();
        found.push(entry);
    }
    found
}

/// The entries that hold an edit for one of the threads `threads`: those
/// recorded for one, and those whose edits a state record moved into
/// one, in sequence order.
pub(super) fn of_threads(state: &State, threads: &[i64]) -> Vec<Indexed> {
    let mut found = std::collections::BTreeMap::new();
    for thread in threads {
        for entry in state.find::<EntryKind>(&BY_THREAD, &thread_key(*thread)) {
            found.insert(entry.sequence, entry.clone());
        }
        for (space, number) in super::states::moved_into(state, *thread) {
            if let Some(entry) = holding(state, &space, number) {
                found.insert(entry.sequence, entry);
            }
        }
    }
    found.into_values().collect()
}

/// The entries `sequences` names, in sequence order.
pub(super) fn at(state: &State, sequences: &[Sequence]) -> Vec<Indexed> {
    let mut found: Vec<Indexed> = (sequences.iter())
        .filter_map(|sequence| state.get::<EntryKind>(&key(*sequence)))
        .cloned()
        .collect();
    found.sort_by_key(|entry| entry.sequence);
    found
}

/// Every entry, in sequence order.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn every(state: &State) -> Vec<Indexed> {
    state.all::<EntryKind>().cloned().collect()
}

/// Whether the space `space` has an entry.
pub(super) fn has_entries(state: &State, space: &SpaceId) -> bool {
    (state.find::<EntryKind>(&BY_SPACE, &Key::new(space.as_str())))
        .next()
        .is_some()
}

/// The spaces with entries of edits in the repository `repository`.
pub(super) fn spaces_in(state: &State, repository: &RepositoryId) -> Vec<SpaceId> {
    let spaces: std::collections::BTreeSet<SpaceId> = (state
        .find::<EntryKind>(&BY_REPOSITORY, &Key::new(repository.as_str())))
    .map(|entry| entry.space.clone())
    .collect();
    spaces.into_iter().collect()
}

/// Whether nothing keeps `entry`: neither the thread it was recorded for,
/// nor a thread a state record moved one of its edits into, nor a post
/// that points at one.
fn unkept(state: &State, entry: &Indexed) -> bool {
    entry.thread.is_none()
        && !super::states::any_in_thread(state, entry)
        && !super::posts::points_at(state, entry.sequence)
}

/// Up to `limit` of the oldest entries of the repository `repository` made
/// before `before` that nothing keeps.
pub(super) fn unkept_before(
    state: &State,
    repository: &RepositoryId,
    before: UnixTime,
    limit: u32,
) -> Vec<Indexed> {
    let mut found: Vec<&Indexed> = (state
        .find::<EntryKind>(&BY_REPOSITORY, &Key::new(repository.as_str())))
    .filter(|entry| entry.made_at < before && unkept(state, entry))
    .collect();
    found.sort_by_key(|entry| (entry.made_at, entry.sequence));
    (found.into_iter().take(limit as usize)).cloned().collect()
}

/// The entries of the space `space` that nothing keeps.
pub(super) fn unkept_of_space(state: &State, space: &SpaceId) -> Vec<Indexed> {
    let mut found: Vec<Indexed> = (of_space(state, space).into_iter())
        .filter(|entry| unkept(state, entry))
        .collect();
    found.sort_by_key(|entry| entry.sequence);
    found
}

/// Drop the entry `indexed` from the index.
pub(super) fn delete(tx: &Write<'_>, indexed: &Indexed) {
    tx.remove(&EntryWriter::new(), &key(indexed.sequence));
}

#[cfg(test)]
mod tests;
