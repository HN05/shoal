//! The removals under way, which the daemon reserves a space for before its
//! final checks and which the transactions that record new work read.
use crate::daemon::removing::Removing;
use anyhow::Result;
use rusqlite::Connection;
use shoal_agents::daemon::Removals;
use shoal_ids::space_ids::SpaceId;

/// The removals under way, as agents ask them whether a space takes work.
pub(crate) struct SpaceRemovals(pub(crate) Removing);

impl Removals for SpaceRemovals {
    fn require_taking_work(&self, db: &Connection, id: &SpaceId) -> Result<()> {
        Removing::require_taking_work(&self.0, db, id)
    }

    fn being_removed(&self, id: &SpaceId) -> bool {
        self.0.reserved(id)
    }
}
