//! The workspaces the store holds.
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::Workspace, state::WorkspaceState};
use shoal_store::{Read, State, Write};

use crate::daemon::SpaceRecords;

/// The workspaces as the store records them.
pub(super) struct Stored;

impl SpaceRecords for Stored {
    fn workspaces(&self, db: &Read<'_>) -> Result<Vec<Workspace>> {
        let query = format!(
            "SELECT {} FROM spaces JOIN workspaces USING(id)",
            shoal_store::WORKSPACE_COLUMNS
        );
        let mut statement = db.prepare(&query)?;
        let rows = statement.query_map([], shoal_store::workspace)?;
        let mut workspaces: Vec<Workspace> = rows.collect::<rusqlite::Result<_>>()?;
        workspaces.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(workspaces)
    }

    fn removal_depth(&self, db: &Connection, id: &SpaceId) -> Result<u32> {
        Absent.removal_depth(db, id)
    }

    fn spaces_kept(&self, db: &Read<'_>, id: &RepositoryId) -> Result<bool> {
        Absent.spaces_kept(db, id)
    }

    fn forget_removed_spaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        Absent.forget_removed_spaces(tx, id)
    }

    fn changing_branch(&self, state: &State, id: &SpaceId) -> bool {
        Absent.changing_branch(state, id)
    }

    fn chats_in(&self, db: &Connection, id: &RepositoryId) -> Result<bool> {
        Absent.chats_in(db, id)
    }

    fn workspace_states(
        &self,
        db: &Connection,
        id: &RepositoryId,
    ) -> Result<BTreeMap<SpaceId, WorkspaceState>> {
        Absent.workspace_states(db, id)
    }

    fn reconcile_workspaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        Absent.reconcile_workspaces(tx, id)
    }

    fn restore_workspace_state(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        state: WorkspaceState,
    ) -> Result<()> {
        Absent.restore_workspace_state(tx, id, state)
    }

    fn rebase_workspace_paths(
        &self,
        tx: &Write<'_>,
        id: &RepositoryId,
        source: &Path,
        destination: &Path,
    ) -> Result<()> {
        Absent.rebase_workspace_paths(tx, id, source, destination)
    }
}

/// The store's workspaces, as a repository nothing else uses sees them: no
/// other space, chat or kept record of it, and none of its workspaces in
/// another lifecycle operation.
pub(super) struct Unused;

impl SpaceRecords for Unused {
    fn workspaces(&self, db: &Read<'_>) -> Result<Vec<Workspace>> {
        Stored.workspaces(db)
    }

    fn removal_depth(&self, db: &Connection, id: &SpaceId) -> Result<u32> {
        Absent.removal_depth(db, id)
    }

    fn spaces_kept(&self, _: &Read<'_>, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn forget_removed_spaces(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }

    fn changing_branch(&self, _: &State, _: &SpaceId) -> bool {
        false
    }

    fn chats_in(&self, _: &Connection, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn workspace_states(
        &self,
        _: &Connection,
        _: &RepositoryId,
    ) -> Result<BTreeMap<SpaceId, WorkspaceState>> {
        Ok(BTreeMap::new())
    }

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

    fn rebase_workspace_paths(
        &self,
        _: &Write<'_>,
        _: &RepositoryId,
        _: &Path,
        _: &Path,
    ) -> Result<()> {
        Ok(())
    }
}
