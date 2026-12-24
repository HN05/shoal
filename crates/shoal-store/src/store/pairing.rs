//! Pairs a reader's snapshot with the records published for it.
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use anyhow::Result;
use rusqlite::{Connection, params};

use super::Live;
use crate::Read;
use crate::log::EntryClass;
use crate::state::State;

pub(super) enum Paired<T, F> {
    Read(T),
    /// The snapshot holds a commit whose records are not published yet, so
    /// the operation did not run.
    Unpublished(F),
}

/// `db` is in a transaction that has read nothing yet.
pub(super) fn read<T, F>(db: &Connection, live: &Live, operation: F) -> Result<Paired<T, F>>
where
    F: FnOnce(&Read<'_>) -> Result<T>,
{
    // Taken before the snapshot, which the first query takes, so the records
    // are never newer than it.
    let state = live.state();
    if holds_later_records(db, &state)? {
        return Ok(Paired::Unpublished(operation));
    }
    operation(&Read::new(db, state.as_ref().clone())).map(Paired::Read)
}

fn holds_later_records(db: &Connection, state: &State) -> Result<bool> {
    let mut later =
        db.prepare_cached("SELECT EXISTS(SELECT 1 FROM log WHERE class=?1 AND sequence>?2)")?;
    let later = later.query_row(params![EntryClass::State, state.sequence()], |row| {
        row.get(0)
    })?;
    Ok(later)
}

/// The writes that are queued and that nothing waits for.
#[derive(Clone, Default)]
pub(super) struct QueuedWrites(Arc<AtomicUsize>);

impl QueuedWrites {
    pub fn begin(&self) -> QueuedWrite {
        self.0.fetch_add(1, Ordering::AcqRel);
        QueuedWrite(self.0.clone())
    }

    pub fn any(&self) -> bool {
        self.0.load(Ordering::Acquire) > 0
    }
}

/// Counts until it drops, once the write ran or was refused.
pub(super) struct QueuedWrite(Arc<AtomicUsize>);

impl Drop for QueuedWrite {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests;
