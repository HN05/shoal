use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SpaceRef;
use shoal_store::Read;
use shoal_store::tree::OwnAgents;

use crate::daemon::TreeRecords;

pub struct Apart;

impl TreeRecords for Apart {
    fn delegated(&self, _: &Read<'_>, _: &SpaceId, _: &OwnAgents) -> Result<Vec<SpaceRef>> {
        Ok(Vec::new())
    }

    fn receiving_paths(
        &self,
        _: &Read<'_>,
        id: &SpaceId,
        _: &OwnAgents,
    ) -> Result<Vec<Vec<SpaceId>>> {
        Ok(vec![vec![id.clone()]])
    }

    fn delegated_elsewhere(
        &self,
        _: &Read<'_>,
        _: &OwnAgents,
    ) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>> {
        Ok(Vec::new())
    }
}
