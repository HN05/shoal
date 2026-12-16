use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::Sender;
use shoal_store::space_records::SpaceKind;
use shoal_store::thread_numbers::{self, ThreadNumberKind};
use shoal_store::watches::{Interest, Route};
use shoal_store::{Key, State};

use super::{PartyNumberKind, PostKind, ThreadStateKind, party_numbers, stored};

pub fn user_turn_interests(id: &SpaceId) -> [Interest; 5] {
    let key = Key::new(id.as_str());
    [
        Interest::in_space::<ThreadStateKind>(id),
        Interest::one::<Post>(key.clone()),
        Interest::one::<Number>(key.clone()),
        Interest::one::<PartyNumber>(key.clone()),
        Interest::one::<PartySpace>(key),
    ]
}

fn user_thread_space(state: &State, thread: i64) -> Option<Key> {
    let row = stored::get(state, thread)?;
    let user = row.opener == Sender::User || row.holder_id.is_root();
    (user && row.is_open() && !row.held).then(|| Key::new(row.space_id.as_str()))
}

struct Post;

impl Route for Post {
    type Source = PostKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| user_thread_space(state, state.get::<PostKind>(key)?.thread_id))
            .collect()
    }
}

struct Number;

impl Route for Number {
    type Source = ThreadNumberKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| user_thread_space(state, state.get::<ThreadNumberKind>(key)?.id))
            .collect()
    }
}

fn fallback_space(state: &State, thread: i64) -> Option<Key> {
    let number = thread_numbers::get(state, thread)?;
    if number.space_number.is_some() {
        return None;
    }
    user_thread_space(state, thread)
}

struct PartyNumber;

impl Route for PartyNumber {
    type Source = PartyNumberKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| fallback_space(state, state.get::<PartyNumberKind>(key)?.thread_id))
            .collect()
    }
}

struct PartySpace;

impl Route for PartySpace {
    type Source = SpaceKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let number = |state: &State| state.get::<SpaceKind>(key).and_then(|space| space.number);
        if number(before) == number(after) {
            return Vec::new();
        }
        let id = SpaceId::from(key.as_str().to_owned());
        [before, after]
            .into_iter()
            .flat_map(|state| {
                party_numbers::threads_of(state, &id)
                    .into_iter()
                    .filter_map(move |thread| fallback_space(state, thread))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
