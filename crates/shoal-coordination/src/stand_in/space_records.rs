use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::SpaceRecords;

impl SpaceRecords for Recorded {
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        shoal_store::require_ready_space(db.state(), id)
    }

    fn require_staying(&self, _state: &shoal_store::State, id: &SpaceId) -> Result<()> {
        if !self.0.moving.lock().unwrap().contains(id) {
            return Ok(());
        }
        let message = format!("space {id} is moving to another machine");
        Err(crate::refusal::Refusal::new(crate::refusal::Reason::MoveInProgress, message).into())
    }
}
