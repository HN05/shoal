//! Each thread's number in the space it is numbered in. Core keeps the
//! numbers, which the records of other schemas name a thread by, and
//! `shoal-coordination` alone writes them.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceNumber;

use crate::kinds::Index;
use crate::{Key, State};
use shoal_protocol::subscriptions::changes::Affected;

crate::stored_record! {
    /// A thread's number, under the thread's ID.
    pub ThreadNumberKind(ThreadNumber) kind threads {
        const UNIQUE: &'static [Index<ThreadNumber>] = &[BY_NUMBER];
        const INDEXES: &'static [Index<ThreadNumber>] = &[BY_SPACE_NUMBER];

        fn key(thread: &ThreadNumber) -> Key {
            key(thread.id)
        }

        fn affects(_state: &State, thread: &ThreadNumber) -> Vec<Affected> {
            vec![Affected::Thread(thread.id)]
        }
    }
    schema = crate::CORE;
    writer = pub ThreadNumberWriter;
    samples = tests::numbers();
}

/// The key of the thread `id`, which a reference to the thread names.
pub fn key(id: i64) -> Key {
    Key::new(id.to_string())
}

/// The thread each number selects.
const BY_NUMBER: Index<ThreadNumber> = Index {
    name: "by_number",
    key: |thread| {
        let space = thread.space_number?;
        Some(Key::of(&[
            &space.get().to_string(),
            &thread.number.to_string(),
        ]))
    },
};

/// The threads numbered in each space.
const BY_SPACE_NUMBER: Index<ThreadNumber> = Index {
    name: "by_space_number",
    key: |thread| (thread.space_number).map(|space| Key::new(space.get().to_string())),
};

/// A thread's number: the number of the space it is numbered in, and its
/// number there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadNumber {
    pub id: i64,
    /// None while its space has no number, which leaves the thread
    /// unnumbered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_number: Option<SpaceNumber>,
    pub number: u32,
}

/// The number of the thread `id`.
pub fn get(state: &State, id: i64) -> Option<&ThreadNumber> {
    state.get::<ThreadNumberKind>(&key(id))
}

/// The thread numbered `number` in the space numbered `space`.
pub fn numbered(state: &State, space: SpaceNumber, number: u32) -> Option<&ThreadNumber> {
    let value = Key::of(&[&space.get().to_string(), &number.to_string()]);
    state.find::<ThreadNumberKind>(&BY_NUMBER, &value).next()
}

/// The numbers the threads numbered in the space numbered `space` hold.
pub fn numbers_in(state: &State, space: SpaceNumber) -> impl Iterator<Item = u32> + '_ {
    let value = Key::new(space.get().to_string());
    (state.find::<ThreadNumberKind>(&BY_SPACE_NUMBER, &value)).map(|thread| thread.number)
}

#[cfg(test)]
mod tests;
