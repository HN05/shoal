//! The removals, which hold no space the service's store calls ready.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Removals;

impl Removals for Recorded {
    fn being_removed(&self, _: &SpaceId) -> bool {
        false
    }

    fn require_taking_work(&self, db: &Connection, id: &SpaceId) -> Result<()> {
        Absent.require_taking_work(db, id)
    }
}
