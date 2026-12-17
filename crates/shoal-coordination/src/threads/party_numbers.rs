use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::stored::{self, ThreadStateKind};
use crate::ids;
use crate::item_numbers;

shoal_store::stored_record! {
    pub(crate) PartyNumberKind(StoredPartyNumber) kind thread_numbers {
        const REFERENCES: &'static [Reference<StoredPartyNumber>] =
            &[Reference::kind::<ThreadStateKind>(
                "thread",
                |number| Some(ids::key(number.thread_id)),
                OnRemove::Cascade,
            )];
        const INDEXES: &'static [Index<StoredPartyNumber>] = &[NUMBERS_BY_THREAD, NUMBERS_BY_SPACE];

        fn key(number: &StoredPartyNumber) -> Key {
            number_key(&number.space_id, number.number)
        }

        fn space(number: &StoredPartyNumber) -> Option<SpaceId> {
            Some(number.space_id.clone())
        }

        fn affects(_state: &State, number: &StoredPartyNumber) -> Vec<Affected> {
            vec![
                Affected::Space(number.space_id.clone()),
                Affected::Thread(number.thread_id),
            ]
        }
    }
    schema = crate::SCHEMA;
    writer = PartyNumberWriter;
    samples = tests::records();
}

const NUMBERS_BY_THREAD: Index<StoredPartyNumber> = Index {
    name: "by_thread",
    key: |number| Some(ids::key(number.thread_id)),
};

const NUMBERS_BY_SPACE: Index<StoredPartyNumber> = Index {
    name: "by_space",
    key: |number| Some(Key::new(number.space_id.as_str())),
};

fn number_key(space: &SpaceId, number: u32) -> Key {
    Key::of(&[space.as_str(), &number.to_string()])
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredPartyNumber {
    pub(crate) space_id: SpaceId,
    pub(crate) number: u32,
    pub(crate) thread_id: i64,
}

/// In the order the spaces joined.
pub(super) fn of_thread(state: &State, thread: i64) -> Vec<(SpaceId, u32)> {
    let mut numbers: Vec<&StoredPartyNumber> = state
        .find::<PartyNumberKind>(&NUMBERS_BY_THREAD, &ids::key(thread))
        .collect();
    numbers.sort_by_key(|number| number.number);
    (numbers.into_iter())
        .map(|number| (number.space_id.clone(), number.number))
        .collect()
}

pub(crate) fn given_by(state: &State, space: &SpaceId) -> Vec<u32> {
    (state.find::<PartyNumberKind>(&NUMBERS_BY_SPACE, &Key::new(space.as_str())))
        .map(|number| number.number)
        .collect()
}

pub(super) fn thread_of(state: &State, space: &SpaceId, number: u32) -> Option<i64> {
    (state.get::<PartyNumberKind>(&number_key(space, number))).map(|number| number.thread_id)
}

fn given(state: &State, space: &SpaceId, thread: i64) -> Option<u32> {
    (state.find::<PartyNumberKind>(&NUMBERS_BY_THREAD, &ids::key(thread)))
        .find(|number| number.space_id == *space)
        .map(|number| number.number)
}

/// A space of another machine takes no number, since that machine keeps
/// its sequence.
pub(super) fn join(tx: &Write<'_>, thread: i64, space: &SpaceId) -> Result<()> {
    let state = tx.state();
    let opened_in = stored::get(&state, thread).is_some_and(|stored| stored.space_id == *space);
    let here = shoal_store::spaces::exists(&state, space);
    if space.is_root() || opened_in || !here || given(&state, space, thread).is_some() {
        return Ok(());
    }
    let number = item_numbers::next(&tx.read(), space)?;
    let party = StoredPartyNumber {
        space_id: space.clone(),
        number: number.item,
        thread_id: thread,
    };
    tx.put(&PartyNumberWriter::new(), party);
    Ok(())
}

pub(super) fn take(tx: &Write<'_>, thread: i64, space: &SpaceId) -> Option<u32> {
    let number = given(&tx.state(), space, thread)?;
    tx.remove(&PartyNumberWriter::new(), &number_key(space, number));
    Some(number)
}

pub(super) fn threads_of(state: &State, space: &SpaceId) -> Vec<i64> {
    (state.find::<PartyNumberKind>(&NUMBERS_BY_SPACE, &Key::new(space.as_str())))
        .map(|number| number.thread_id)
        .collect()
}

pub(super) fn forget_space(tx: &Write<'_>, id: &SpaceId) {
    for number in given_by(&tx.state(), id) {
        tx.remove(&PartyNumberWriter::new(), &number_key(id, number));
    }
}

pub(crate) fn holds(state: &State, id: &SpaceId, number: u32) -> bool {
    thread_of(state, id, number).is_some()
}

#[cfg(test)]
mod tests;
