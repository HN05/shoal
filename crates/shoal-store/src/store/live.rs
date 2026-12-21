use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use arc_swap::ArcSwap;
use tokio::sync::Notify;

use crate::batches::{Batch, Batches};
use crate::kinds::KindInfo;
use crate::log::Sequence;
use crate::schema::Schema;
use crate::state::State;
use crate::watches::Watchers;
use crate::write::Committed;

/// Whatever the last snapshot takes, so a small state is not written again
/// after each write.
pub(crate) const SNAPSHOT_FLOOR: u64 = 1 << 20;

pub(crate) struct Live {
    state: ArcSwap<State>,
    kinds: Vec<&'static dyn KindInfo>,
    tail: AtomicU64,
    snapshot: Mutex<Taken>,
    pub due: Arc<Notify>,
    pub batches: Batches,
    pub watchers: Watchers,
}

impl Live {
    pub fn new(schemas: &[&'static Schema], state: State, snapshot: Taken, tail: u64) -> Self {
        let kinds = kinds_of(schemas);
        Self {
            state: ArcSwap::from_pointee(state),
            kinds,
            tail: AtomicU64::new(tail),
            snapshot: Mutex::new(snapshot),
            due: Arc::new(Notify::new()),
            batches: Batches::new(),
            watchers: Watchers::default(),
        }
    }

    /// For a write that touches none before the records are migrated, as
    /// opening's does.
    pub fn unloaded(schemas: &[&'static Schema]) -> Self {
        Self::new(schemas, State::empty(&kinds_of(schemas)), Taken::NONE, 0)
    }

    /// For a write on a test's own connection, which leaves out the kinds
    /// `schemas` lack. A database without the change log, as a test's bare
    /// tables, holds no records.
    #[cfg(any(test, feature = "test-support"))]
    pub fn loaded(db: &rusqlite::Connection, schemas: &[&'static Schema]) -> anyhow::Result<Self> {
        use crate::state::load::{self, Unknown};

        let kinds = kinds_of(schemas);
        let state = match kinds.is_empty()
            || !crate::exists(
                db,
                "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='log'",
                [],
            )? {
            true => State::empty(&kinds),
            false => load::load(db, &kinds, Unknown::Skip)?,
        };
        Ok(Self::new(schemas, state, Taken::NONE, 0))
    }

    pub fn state(&self) -> Arc<State> {
        self.state.load_full()
    }

    pub fn kinds(&self) -> &[&'static dyn KindInfo] {
        &self.kinds
    }

    pub fn knows(&self, kind: &str) -> bool {
        self.kinds.iter().any(|info| info.name() == kind)
    }

    /// Once SQLite committed it. Wakes the snapshot task when the tail outgrew
    /// the last snapshot.
    pub fn publish(&self, committed: Committed) {
        let batch = Arc::new(Batch {
            state: Arc::new(committed.state),
            changed: committed.changed,
        });
        let before = self.state.swap(batch.state.clone());
        self.batches.publish(batch.clone());
        self.watchers.publish(&before, &batch);
        self.count_tail(committed.bytes);
    }

    fn count_tail(&self, bytes: u64) {
        let tail = self.tail.fetch_add(bytes, Ordering::Relaxed) + bytes;
        let snapshot = self.snapshot.lock().unwrap().bytes;
        if tail > snapshot.max(SNAPSHOT_FLOOR) {
            self.due.notify_one();
        }
    }

    pub fn snapshot_taken(&self, taken: Taken, tail: u64) {
        *self.snapshot.lock().unwrap() = taken;
        self.tail
            .fetch_sub(tail.min(self.tail()), Ordering::Relaxed);
    }

    /// A removal's entry has no body, so the tail's bytes cannot tell.
    pub fn unsnapshotted(&self) -> bool {
        self.state().sequence() > self.snapshot.lock().unwrap().sequence
    }

    pub fn tail(&self) -> u64 {
        self.tail.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Taken {
    pub sequence: Sequence,
    pub bytes: u64,
}

impl Taken {
    pub const NONE: Self = Self {
        sequence: Sequence::START,
        bytes: 0,
    };
}

fn kinds_of(schemas: &[&'static Schema]) -> Vec<&'static dyn KindInfo> {
    (schemas.iter())
        .flat_map(|schema| schema.kinds.iter().copied())
        .collect()
}
