//! The tree of spaces, for the tests whose spaces are all at its top.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::SpaceRef;
use shoal_store::tree::OwnAgents;

use crate::daemon::TreeRecords;

/// Spaces none of which is below another, so each receives only its own
/// activity.
pub struct Apart;

impl TreeRecords for Apart {
    fn delegated(
        &self,
        db: &Connection,
        id: &SpaceId,
        agents: &OwnAgents,
    ) -> Result<Vec<SpaceRef>> {
        Absent.delegated(db, id, agents)
    }

    fn receiving_paths(
        &self,
        _: &Connection,
        id: &SpaceId,
        _: &OwnAgents,
    ) -> Result<Vec<Vec<SpaceId>>> {
        Ok(vec![vec![id.clone()]])
    }

    fn delegated_elsewhere(
        &self,
        db: &Connection,
        agents: &OwnAgents,
    ) -> Result<Vec<(SpaceId, Vec<SpaceRef>)>> {
        Absent.delegated_elsewhere(db, agents)
    }
}
