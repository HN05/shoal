use std::{collections::HashSet, marker::PhantomData};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::Thread;
use shoal_store::{
    Key, Read, State,
    kinds::Kind,
    thread_numbers::{self, ThreadNumberKind},
    watches::{Interest, Route},
};

use super::{
    party_numbers::{self, PartyNumberKind},
    records,
    stored::{self, PostKind, ThreadStateKind},
};

trait OfThread: Kind {
    fn thread(record: &Self::Record) -> i64;
}

impl OfThread for ThreadStateKind {
    fn thread(record: &Self::Record) -> i64 {
        record.id
    }
}

impl OfThread for PostKind {
    fn thread(record: &Self::Record) -> i64 {
        record.thread_id
    }
}

impl OfThread for PartyNumberKind {
    fn thread(record: &Self::Record) -> i64 {
        record.thread_id
    }
}

struct Turn<K>(PhantomData<K>);

impl<K: OfThread> Route for Turn<K> {
    type Source = K;
    type Target = ThreadNumberKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        [before, after]
            .into_iter()
            .filter_map(|state| state.get::<K>(key))
            .map(|record| thread_numbers::key(K::thread(record)))
            .collect()
    }
}

pub fn interests() -> [Interest; 4] {
    [
        Interest::all::<ThreadNumberKind>(),
        Interest::all::<Turn<ThreadStateKind>>(),
        Interest::all::<Turn<PostKind>>(),
        Interest::all::<Turn<PartyNumberKind>>(),
    ]
}

pub fn involving(state: &State, space: &SpaceId) -> Vec<i64> {
    let key = Key::new(space.as_str());
    let indexes = [
        &stored::THREADS_BY_SPACE,
        &stored::BY_OPENER,
        &stored::BY_HOLDER,
    ];
    indexes
        .into_iter()
        .flat_map(|index| stored::find(state, index, &key))
        .filter(|thread| thread.is_open())
        .map(|thread| thread.id)
        .chain(party_numbers::threads_of(state, space))
        .collect()
}

pub fn waiting(read: &Read<'_>, ids: Option<&HashSet<i64>>) -> Result<Vec<Thread>> {
    let state = read.state();
    let selected: Vec<_> = match ids {
        None => stored::all(state).collect(),
        Some(ids) => ids
            .iter()
            .filter_map(|id| stored::get(state, *id))
            .collect(),
    };
    let open = selected
        .into_iter()
        .filter(|thread| thread.is_open() && !thread.held);
    let threads = records::turns(read, open)?;
    Ok(threads
        .into_iter()
        .filter(records::is_numbered)
        .filter(Thread::is_waiting)
        .collect())
}

#[cfg(test)]
mod tests;
