use std::ops::Deref;

use rusqlite::Connection;

use crate::state::State;

/// [`Store::read`] hands one over its deferred transaction, and
/// [`Write::read`] one over the write's own changes so far.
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

    pub fn backup_to(&self, destination: &std::path::Path) -> rusqlite::Result<()> {
        self.db.backup(
            rusqlite::MAIN_DB,
            destination,
            rusqlite::backup::NO_PROGRESS,
        )
    }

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
