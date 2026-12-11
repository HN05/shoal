//! The tree of spaces, for the tests whose spaces are all at its top.
use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SpaceRef;
use shoal_store::tree::OwnAgents;
use shoal_store::{Read, State};

use crate::daemon::TreeRecords;

/// Spaces none of which is below another, so each receives only its own
/// activity.
pub struct Apart;

impl TreeRecords for Apart {
    fn delegated(&self, db: &Read<'_>, id: &SpaceId, agents: &OwnAgents) -> Result<Vec<SpaceRef>> {
        Absent.delegated(db, id, agents)
    }

    fn receiving_paths(&self, _: &State, id: &SpaceId, _: &OwnAgents) -> Vec<Vec<SpaceId>> {
        vec![vec![id.clone()]]
    }

    fn delegated_elsewhere(
        &self,
        db: &Read<'_>,
        agents: &OwnAgents,
    ) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>> {
        Absent.delegated_elsewhere(db, agents)
    }
}
