//! The threads' records: the spaces a test makes wait for a thread's holder.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::ThreadRecords;

impl ThreadRecords for Recorded {
    fn waits_for_holder(&self, _: &Connection, id: &SpaceId) -> Result<bool> {
        Ok(self.waiting_threads.lock().unwrap().contains(id))
    }
}
