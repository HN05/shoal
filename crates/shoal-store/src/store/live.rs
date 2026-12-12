//! The live state a store publishes, with what its writes need of it: the
//! kinds it knows, the boundary between them and the tables, and the
//! bytes the log has taken since the last snapshot.
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use arc_swap::ArcSwap;
use tokio::sync::Notify;

use crate::batches::{Batch, Batches};
use crate::boundary::Boundary;
use crate::kinds::KindInfo;
use crate::log::Sequence;
use crate::schema::Schema;
use crate::state::State;
use crate::write::Committed;

/// The fewest bytes of state entries that make a snapshot due, whatever
/// the last snapshot takes, so a small state is not written again after
/// each write.
pub(crate) const SNAPSHOT_FLOOR: u64 = 1 << 20;

pub(crate) struct Live {
    state: ArcSwap<State>,
    kinds: Vec<&'static dyn KindInfo>,
    pub boundary: Boundary,
    /// The bytes the state entries since the last snapshot take.
    tail: AtomicU64,
    /// The last snapshot.
    snapshot: Mutex<Taken>,
    /// Wakes the task that takes snapshots once the tail outgrows the last
    /// one.
    pub due: Arc<Notify>,
    pub batches: Batches,
}

impl Live {
    /// The live state of `schemas`, starting from `state`, whose last
    /// snapshot is `snapshot` and whose tail takes `tail` bytes.
    pub fn new(schemas: &[&'static Schema], state: State, snapshot: Taken, tail: u64) -> Self {
        let kinds = kinds_of(schemas);
        Self {
            boundary: Boundary::of(schemas, &kinds),
            state: ArcSwap::from_pointee(state),
            kinds,
            tail: AtomicU64::new(tail),
            snapshot: Mutex::new(snapshot),
            due: Arc::new(Notify::new()),
            batches: Batches::new(),
        }
    }

    /// A live state of `schemas` that holds no records, for a write that
    /// touches none before the records are migrated, as opening's does.
    pub fn unloaded(schemas: &[&'static Schema]) -> Self {
        Self::new(schemas, State::empty(&kinds_of(schemas)), Taken::NONE, 0)
    }

    /// The live state of `schemas` that `db` keeps, for a write on a test's
    /// own connection, which leaves out the kinds `schemas` lack. A
    /// database without the change log, as a test's bare tables, holds no
    /// records.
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

    /// Publish the state a commit left, once SQLite committed it, with the
    /// records it changed, and wake the snapshot task when the tail outgrew
    /// the last snapshot.
    pub fn publish(&self, committed: Committed) {
        let state = Arc::new(committed.state);
        self.state.store(state.clone());
        let changed = committed.changed;
        self.batches.publish(Batch { state, changed });
        let tail = self.tail.fetch_add(committed.bytes, Ordering::Relaxed) + committed.bytes;
        let snapshot = self.snapshot.lock().unwrap().bytes;
        if tail > snapshot.max(SNAPSHOT_FLOOR) {
            self.due.notify_one();
        }
    }

    /// Count the snapshot `taken` of the state that had `tail` bytes
    /// behind it when the snapshot read it.
    pub fn snapshot_taken(&self, taken: Taken, tail: u64) {
        *self.snapshot.lock().unwrap() = taken;
        self.tail
            .fetch_sub(tail.min(self.tail()), Ordering::Relaxed);
    }

    /// Whether the state holds changes the last snapshot lacks. A removal's
    /// entry has no body, so the tail's bytes cannot tell.
    pub fn unsnapshotted(&self) -> bool {
        self.state().sequence() > self.snapshot.lock().unwrap().sequence
    }

    /// The bytes the state entries since the last snapshot take.
    pub fn tail(&self) -> u64 {
        self.tail.load(Ordering::Relaxed)
    }
}

/// A snapshot the store took: the sequence number of the state it holds,
/// and the bytes it takes.
#[derive(Clone, Copy)]
pub(crate) struct Taken {
    pub sequence: Sequence,
    pub bytes: u64,
}

impl Taken {
    /// What a store without a snapshot counts as its last.
    pub const NONE: Self = Self {
        sequence: Sequence::START,
        bytes: 0,
    };
}

/// The kinds of `schemas`, in their order.
fn kinds_of(schemas: &[&'static Schema]) -> Vec<&'static dyn KindInfo> {
    (schemas.iter())
        .flat_map(|schema| schema.kinds.iter().copied())
        .collect()
}
