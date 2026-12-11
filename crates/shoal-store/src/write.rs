//! The write transaction, which marks the functions that write. It
//! overlays the live state with the record changes its operation makes,
//! and its commit checks them, appends them to the log and publishes the
//! new state.
use std::sync::atomic::{AtomicBool, Ordering};
use std::{cell::RefCell, ops::Deref, sync::Arc};

use anyhow::Result;
use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::Read;
use crate::kinds::{Key, Kind, Writer};
use crate::state::State;
use crate::store::Live;

mod commit;
mod overlay;

use overlay::Overlay;

pub(crate) use commit::Committed;

/// An immediate transaction, which only the store begins. A function that
/// writes takes it, so it cannot run inside
/// [`Store::read`](crate::Store::read). It derefs to the connection for
/// the tables that have not moved into records, and
/// [`Write::state`] reads the records as the transaction leaves them.
pub struct Write<'c> {
    tx: Transaction<'c>,
    overlay: RefCell<Overlay>,
    live: Arc<Live>,
    made: CommitFlag,
}

impl<'c> Write<'c> {
    /// A transaction on a connection of its own, as a test's, over the
    /// records of core's kinds that `db` holds.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn begin(db: &'c mut Connection) -> Result<Self> {
        let live = Arc::new(Live::loaded(db, &[&crate::CORE])?);
        Self::begin_live(db, live)
    }

    /// A transaction over `live`'s state, which its commit publishes.
    pub(crate) fn begin_live(db: &'c mut Connection, live: Arc<Live>) -> Result<Self> {
        live.boundary.install(db)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::boundary::clear(&tx)?;
        let overlay = RefCell::new(Overlay::new(live.state()));
        let made = CommitFlag::default();
        Ok(Self {
            tx,
            overlay,
            live,
            made,
        })
    }

    /// The records as this transaction leaves them so far. The copy is
    /// cheap, since it shares what later changes leave alone, and holds no
    /// borrow of the transaction, which its next change would conflict
    /// with.
    pub fn state(&self) -> State {
        self.overlay.borrow().state().clone()
    }

    /// The tables and records as this transaction leaves them so far, for a
    /// function that reads both.
    pub fn read(&self) -> Read<'_> {
        Read::new(&self.tx, self.state())
    }

    /// Put `record` under its key, replacing the record there. The commit
    /// checks its references, its unique indexes and its lifecycle.
    pub fn put<W: Writer>(&self, _writer: &W, record: <W::Kind as Kind>::Record) {
        (self.overlay.borrow_mut()).put(<W::Kind as Kind>::info(), Arc::new(record));
    }

    /// Put `record` as [`Self::put`] does, from whatever state the record
    /// it replaces holds, as a test does to start there.
    #[cfg(any(test, feature = "test-support"))]
    pub fn put_in_any_state<W: Writer>(&self, _writer: &W, record: <W::Kind as Kind>::Record) {
        (self.overlay.borrow_mut()).put_in_any_state(<W::Kind as Kind>::info(), Arc::new(record));
    }

    /// Remove the record of `W`'s kind under `key`, and say whether there
    /// was one. The commit removes or refuses what refers to it.
    pub fn remove<W: Writer>(&self, _writer: &W, key: &Key) -> bool {
        (self.overlay.borrow_mut()).remove(<W::Kind as Kind>::info(), key)
    }

    /// Keep the changes: check the record changes, append them to the log,
    /// commit and publish the new state. Dropping the transaction instead
    /// rolls them back.
    pub fn commit(self) -> Result<()> {
        let Self {
            tx,
            overlay,
            live,
            made,
        } = self;
        let committed = commit::settle(&tx, overlay.into_inner(), &live)?;
        tx.commit()?;
        if let Some(committed) = committed {
            live.publish(committed);
        }
        made.0.store(true, Ordering::Release);
        Ok(())
    }

    /// Whether this transaction committed, which a value it made can ask
    /// once the transaction ended.
    pub fn committed(&self) -> CommitFlag {
        self.made.clone()
    }
}

impl Deref for Write<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.tx
    }
}

/// Whether a [`Write`] committed: false while it runs, and for good once it
/// rolled back.
#[derive(Clone, Debug, Default)]
pub struct CommitFlag(Arc<AtomicBool>);

impl CommitFlag {
    pub fn get(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests;
