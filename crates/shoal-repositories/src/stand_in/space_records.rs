//! The workspaces the store holds.
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::Workspace, state::WorkspaceState};
use shoal_store::{Read, State, Write};

use crate::daemon::SpaceRecords;

/// The workspaces as the store records them.
pub(super) struct Stored;

impl SpaceRecords for Stored {
    fn worktree_users(
        &self,
        state: &State,
        id: &shoal_ids::worktree_ids::WorktreeId,
    ) -> Vec<SpaceId> {
        Absent.worktree_users(state, id)
    }
    fn workspaces(&self, db: &Read<'_>) -> Result<Vec<Workspace>> {
        let mut workspaces = shoal_store::spaces::workspaces_among(db.state(), None)?;
        workspaces.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(workspaces)
    }

    fn removal_depth(&self, state: &State, id: &SpaceId) -> u32 {
        Absent.removal_depth(state, id)
    }

    fn spaces_kept(&self, state: &State, id: &RepositoryId) -> bool {
        Absent.spaces_kept(state, id)
    }

    fn forget_removed_spaces(&self, tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
        Absent.forget_removed_spaces(tx, id)
    }

    fn changing_branch(&self, state: &State, id: &SpaceId) -> bool {
        Absent.changing_branch(state, id)
    }

    fn chats_in(&self, state: &State, id: &RepositoryId) -> bool {
        Absent.chats_in(state, id)
    }

    fn workspace_states(
        &self,
        state: &State,
        id: &RepositoryId,
    ) -> BTreeMap<SpaceId, WorkspaceState> {
        Absent.workspace_states(state, id)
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
    fn worktree_users(
        &self,
        state: &State,
        id: &shoal_ids::worktree_ids::WorktreeId,
    ) -> Vec<SpaceId> {
        Absent.worktree_users(state, id)
    }
    fn workspaces(&self, db: &Read<'_>) -> Result<Vec<Workspace>> {
        Stored.workspaces(db)
    }

    fn removal_depth(&self, state: &State, id: &SpaceId) -> u32 {
        Absent.removal_depth(state, id)
    }

    fn spaces_kept(&self, _: &State, _: &RepositoryId) -> bool {
        false
    }

    fn forget_removed_spaces(&self, _: &Write<'_>, _: &RepositoryId) -> Result<()> {
        Ok(())
    }

    fn changing_branch(&self, _: &State, _: &SpaceId) -> bool {
        false
    }

    fn chats_in(&self, _: &State, _: &RepositoryId) -> bool {
        false
    }

    fn workspace_states(&self, _: &State, _: &RepositoryId) -> BTreeMap<SpaceId, WorkspaceState> {
        BTreeMap::new()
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
