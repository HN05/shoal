//! The write transaction, which marks the functions that write.
use std::ops::Deref;

use anyhow::Result;
use rusqlite::{Connection, Transaction, TransactionBehavior};

/// An immediate transaction, which only the store begins. A function that
/// writes takes it, so it cannot run inside
/// [`Store::read`](crate::Store::read). It derefs to the connection for
/// reads.
pub struct Write<'c>(Transaction<'c>);

impl<'c> Write<'c> {
    pub(crate) fn begin(db: &'c mut Connection) -> Result<Self> {
        Ok(Self(db.transaction_with_behavior(
            TransactionBehavior::Immediate,
        )?))
    }

    /// Keep the changes. Dropping the transaction instead rolls them back.
    pub fn commit(self) -> Result<()> {
        Ok(self.0.commit()?)
    }
}

impl Deref for Write<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.0
    }
}
