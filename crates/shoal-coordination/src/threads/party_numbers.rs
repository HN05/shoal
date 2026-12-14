//! The number each space that takes part in a thread gives it, beside the
//! canonical one core's row keeps for the space the thread was opened in,
//! as `docs/design/coordination.md` states under Numbers.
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
    /// The number a space that takes part in a thread gives it, other
    /// than the space the thread was opened in. It goes with the thread.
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

/// The spaces that number the thread `thread` besides the one it was
/// opened in, each with its number, in the order they joined.
pub(super) fn of_thread(state: &State, thread: i64) -> Vec<(SpaceId, u32)> {
    let mut numbers: Vec<&StoredPartyNumber> = state
        .find::<PartyNumberKind>(&NUMBERS_BY_THREAD, &ids::key(thread))
        .collect();
    numbers.sort_by_key(|number| number.number);
    (numbers.into_iter())
        .map(|number| (number.space_id.clone(), number.number))
        .collect()
}

/// The numbers the space `space` gives threads it did not open.
pub(crate) fn given_by(state: &State, space: &SpaceId) -> Vec<u32> {
    (state.find::<PartyNumberKind>(&NUMBERS_BY_SPACE, &Key::new(space.as_str())))
        .map(|number| number.number)
        .collect()
}

/// The thread the space `space` numbers `number`, unless it opened it.
pub(super) fn thread_of(state: &State, space: &SpaceId, number: u32) -> Option<i64> {
    (state.get::<PartyNumberKind>(&number_key(space, number))).map(|number| number.thread_id)
}

/// The number the space `space` gives the thread `thread`, unless it
/// opened it.
fn given(state: &State, space: &SpaceId, thread: i64) -> Option<u32> {
    (state.find::<PartyNumberKind>(&NUMBERS_BY_THREAD, &ids::key(thread)))
        .find(|number| number.space_id == *space)
        .map(|number| number.number)
}

/// Have the space `space` number the thread `thread` as it joins it, with
/// the next number of its sequence. The space the thread was opened in,
/// one that numbers it already, the user and a space of another machine,
/// whose sequence that machine keeps, take no number.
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

/// Take the number the space `space` gives the thread `thread` away from
/// it, as it becomes the space the thread is numbered in; the number.
pub(super) fn take(tx: &Write<'_>, thread: i64, space: &SpaceId) -> Option<u32> {
    let number = given(&tx.state(), space, thread)?;
    tx.remove(&PartyNumberWriter::new(), &number_key(space, number));
    Some(number)
}

/// The threads the space `space` numbers but did not open.
pub(super) fn threads_of(state: &State, space: &SpaceId) -> Vec<i64> {
    (state.find::<PartyNumberKind>(&NUMBERS_BY_SPACE, &Key::new(space.as_str())))
        .map(|number| number.thread_id)
        .collect()
}

/// Drop the numbers the space `id` gives, once this machine keeps no
/// record of it.
pub(super) fn forget_space(tx: &Write<'_>, id: &SpaceId) {
    for number in given_by(&tx.state(), id) {
        tx.remove(&PartyNumberWriter::new(), &number_key(id, number));
    }
}

/// Whether the space `id` gives a thread it did not open the number
/// `number`.
pub(crate) fn holds(state: &State, id: &SpaceId, number: u32) -> bool {
    thread_of(state, id, number).is_some()
}

#[cfg(test)]
mod tests;
