//! The workspaces the store holds.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::Workspace, state::WorkspaceState};
use shoal_store::Write;

use shoal_daemon_base::Absent;

use crate::daemon::SpaceRecords;

/// The workspaces as the store records them.
pub(super) struct Stored;

impl SpaceRecords for Stored {
    fn workspaces(&self, db: &Connection) -> Result<Vec<Workspace>> {
        let query = format!(
            "SELECT {} FROM spaces JOIN workspaces USING(id) ORDER BY name",
            shoal_store::WORKSPACE_COLUMNS
        );
        let mut statement = db.prepare(&query)?;
        let rows = statement.query_map([], shoal_store::workspace)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn removal_depth(&self, db: &Connection, id: &SpaceId) -> Result<u32> {
        Absent.removal_depth(db, id)
    }

    /// A move's tests read no workspace's state.
    fn reconcile_workspaces(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }

    fn restore_workspace_state(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        state: WorkspaceState,
    ) -> Result<()> {
        Absent.restore_workspace_state(tx, id, state)
    }
}
