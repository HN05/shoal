use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceNumber;

use crate::kinds::Index;
use crate::{Key, State};
use shoal_protocol::subscriptions::changes::Affected;

crate::stored_record! {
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

pub fn key(id: i64) -> Key {
    Key::new(id.to_string())
}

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

const BY_SPACE_NUMBER: Index<ThreadNumber> = Index {
    name: "by_space_number",
    key: |thread| (thread.space_number).map(|space| Key::new(space.get().to_string())),
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadNumber {
    pub id: i64,
    /// None while its space has no number, which leaves the thread
    /// unnumbered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_number: Option<SpaceNumber>,
    pub number: u32,
}

pub fn get(state: &State, id: i64) -> Option<&ThreadNumber> {
    state.get::<ThreadNumberKind>(&key(id))
}

pub fn numbered(state: &State, space: SpaceNumber, number: u32) -> Option<&ThreadNumber> {
    let value = Key::of(&[&space.get().to_string(), &number.to_string()]);
    state.find::<ThreadNumberKind>(&BY_NUMBER, &value).next()
}

pub fn numbers_in(state: &State, space: SpaceNumber) -> impl Iterator<Item = u32> + '_ {
    let value = Key::new(space.get().to_string());
    (state.find::<ThreadNumberKind>(&BY_SPACE_NUMBER, &value)).map(|thread| thread.number)
}

#[cfg(test)]
mod tests;
