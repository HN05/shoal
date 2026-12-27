use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use crate::stand_in::Recorded;

impl shoal_coordination::daemon::SpaceRecords for Recorded {
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        self.removing.require_taking_work(db, id)
    }
}
