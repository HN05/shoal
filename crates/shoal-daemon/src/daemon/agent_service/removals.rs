use crate::daemon::removing::Removing;
use anyhow::Result;
use shoal_agents::daemon::Removals;
use shoal_ids::space_ids::SpaceId;

pub(crate) struct SpaceRemovals(pub(crate) Removing);

impl Removals for SpaceRemovals {
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        Removing::require_taking_work(&self.0, db, id)
    }

    fn being_removed(&self, id: &SpaceId) -> bool {
        self.0.reserved(id)
    }
}
