//! The workspaces the test records.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_forge_types::{
    items::{link::Selection, reference::ItemRef},
    numbers::PullNumber,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    model::{Selected, Space, Workspace},
    space_names::SpaceSelector,
};
use shoal_refs::BranchName;

use super::StandIn;
use crate::{daemon::Spaces, space::LinkSpace};

impl Spaces for StandIn {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        let space = self.selected(selector).map(Space::from);
        Box::pin(async { space })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Absent.find_space(id)
    }

    /// Every recorded worktree is the workspace's own.
    fn verify_space<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn select_items<'a>(
        &'a self,
        space: &'a LinkSpace,
        selection: &'a Selection,
        elsewhere: bool,
    ) -> BoxFuture<'a, Result<Selected>> {
        Absent.select_items(space, selection, elsewhere)
    }

    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>> {
        let spaces = self.workspaces.iter().cloned().map(Space::from).collect();
        Box::pin(async { Ok(spaces) })
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Absent.workspace(selector)
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Absent.workspace_by_id(id)
    }

    fn workspaces_within<'a>(
        &'a self,
        root: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>> {
        Absent.workspaces_within(root)
    }

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Absent.verify_worktree(workspace)
    }

    fn branch_owner<'a>(
        &'a self,
        id: &'a RepositoryId,
        branch: &'a BranchName,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Absent.branch_owner(id, branch)
    }

    fn pull_workspace<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: &'a ItemRef,
        number: PullNumber,
    ) -> BoxFuture<'a, Result<Option<Workspace>>> {
        Absent.pull_workspace(id, url, number)
    }
}
