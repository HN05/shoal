//! The removals, which hold the spaces a test says and no space the
//! service's store calls ready.
use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Removals;

impl Removals for Recorded {
    fn being_removed(&self, id: &SpaceId) -> bool {
        self.removing.lock().unwrap().contains(id)
    }

    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        Absent.require_taking_work(db, id)
    }
}
