//! The view a read takes of the store: its transaction's tables with the
//! records of the same commit, which a read of both needs while some tables
//! have not moved into records.
use std::ops::Deref;

use rusqlite::Connection;

use crate::state::State;

/// Tables and records as one commit left them. [`Store::read`] hands one
/// over its deferred transaction, and [`Write::read`] one over the write's
/// own changes so far. It derefs to the connection for the tables, and
/// [`Read::state`] reads the records.
///
/// [`Store::read`]: crate::Store::read
/// [`Write::read`]: crate::Write::read
pub struct Read<'c> {
    db: &'c Connection,
    state: State,
}

impl<'c> Read<'c> {
    pub(crate) fn new(db: &'c Connection, state: State) -> Self {
        Self { db, state }
    }

    /// The records as of the commit the tables show.
    pub fn state(&self) -> &State {
        &self.state
    }
}

impl Deref for Read<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.db
    }
}
