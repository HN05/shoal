//! The alerts the store records.
use anyhow::Result;
use shoal_store::Write;

use crate::daemon::AlertRecords;

/// The alerts as the store records them.
pub(super) struct Stored;

impl AlertRecords for Stored {
    fn renumber_alert(&self, tx: &Write<'_>, from: i64, to: i64) -> Result<bool> {
        Ok(shoal_daemon_base::alerts::numbering::renumber(tx, from, to))
    }
}
