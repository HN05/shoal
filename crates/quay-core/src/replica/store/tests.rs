use std::{
    pin::pin,
    task::{Context, Poll, Waker},
};

use shoal_protocol::subscriptions::Update;

use super::{MemoryStore, ReplicaStore};
use crate::{
    fixtures::{at, space, workspace},
    replica::{ReplicaBatch, Source},
};

/// The output of `future`, which a memory store's futures have at once.
fn ready<T>(future: impl Future<Output = T>) -> T {
    let mut context = Context::from_waker(Waker::noop());
    match pin!(future).poll(&mut context) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("a memory store never waits"),
    }
}

#[test]
fn a_memory_store_loads_what_it_was_written() {
    let mut store = MemoryStore::default();
    let update = Update::Snapshot {
        records: vec![space(workspace("a", 1, "a", 0))],
        resynced: false,
    };
    let batch = ReplicaBatch::of_update(Source::local(), update, at(10));
    ready(store.write(&batch)).unwrap();
    let contents = ready(store.load()).unwrap();
    let keys: Vec<_> = (contents.records.iter())
        .map(|(source, record)| (source.as_str().to_owned(), record.key().id))
        .collect();
    assert_eq!(keys, [("local".to_owned(), "a".to_owned())]);
    assert_eq!(contents.sources[0].1.last_current, Some(at(10)));
}
