use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::SpaceRecords;

impl SpaceRecords for Recorded {
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        shoal_store::require_ready_space(db.state(), id)
    }
}
