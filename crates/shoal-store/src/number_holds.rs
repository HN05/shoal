//! The space numbers that approval requests hold after the space that
//! proposed them is gone, which spaces' numbering reads and
//! `shoal-coordination` alone writes.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceNumber;

use crate::kinds::{Index, OnRemove, Reference};
use crate::repositories::RepositoryKind;
use crate::{Key, State};

crate::stored_record! {
    /// The number of the space that proposed a request its repository
    /// owns, held from other spaces while the request lasts.
    pub NumberHoldKind(NumberHold) kind space_number_holds {
        const REFERENCES: &'static [Reference<NumberHold>] = &[REPOSITORY];
        const INDEXES: &'static [Index<NumberHold>] = &[BY_NUMBER];

        fn key(hold: &NumberHold) -> Key {
            Key::new(hold.request_id.as_str())
        }
    }
    schema = crate::CORE;
    writer = pub NumberHoldWriter;
    samples = tests::holds();
}

/// A hold goes with its repository.
const REPOSITORY: Reference<NumberHold> = Reference::kind::<RepositoryKind>(
    "repository",
    |hold| Some(Key::new(hold.repository_id.as_str())),
    OnRemove::Cascade,
);

/// The holds of each number.
const BY_NUMBER: Index<NumberHold> = Index {
    name: "by_number",
    key: |hold| Some(number_key(hold.number)),
};

fn number_key(number: SpaceNumber) -> Key {
    Key::new(number.get().to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NumberHold {
    /// The key of the request that holds the number.
    pub request_id: String,
    pub repository_id: RepositoryId,
    pub number: SpaceNumber,
}

/// The hold of the request `key`.
pub fn hold<'s>(state: &'s State, key: &str) -> Option<&'s NumberHold> {
    state.get::<NumberHoldKind>(&Key::new(key))
}

/// Every number a request holds, once for each request.
pub fn held(state: &State) -> impl Iterator<Item = SpaceNumber> + '_ {
    state.all::<NumberHoldKind>().map(|hold| hold.number)
}

/// Whether a request holds `number`.
pub fn holds(state: &State, number: SpaceNumber) -> bool {
    (state.find::<NumberHoldKind>(&BY_NUMBER, &number_key(number)))
        .next()
        .is_some()
}

#[cfg(test)]
mod tests;
