//! The records of alerts, for the tests whose agents have none waiting.
use std::path::PathBuf;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::daemon::AlertRecords;

/// Spaces whose agents have no alert waiting, and hold no files.
pub(crate) struct Unread;

impl AlertRecords for Unread {
    fn hand_alerts_to_user(&self, _: &Write<'_>, _: &SpaceId) -> Result<Option<i64>> {
        Ok(Default::default())
    }

    fn ensure_holders_fit(&self, _: &Connection, _: &[PathBuf]) -> Result<()> {
        Ok(())
    }
}
