use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_forge_types::{
    items::{link::Selection, reference::ItemRef},
    numbers::PullNumber,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::{
    model::{Selected, Space, Workspace},
    space_names::SpaceSelector,
};
use shoal_refs::BranchName;

use super::{NOT_RECORDED, StandIn};
use crate::{daemon::Spaces, space::LinkSpace};

impl Spaces for StandIn {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        let space = self.selected_space(selector);
        Box::pin(async { space })
    }

    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        let space = self.selected_space(selector);
        Box::pin(async { Ok(space?.id) })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        let space = self.recorded_space(id);
        Box::pin(async { Ok(space) })
    }

    fn acting_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        let space = self.recorded_space(id);
        Box::pin(async move { space.with_context(|| format!("no space {id}")) })
    }

    fn verify_space<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>> {
        let verified = self.ensure_in_place(&space.id);
        Box::pin(async { verified })
    }

    fn select_items<'a>(
        &'a self,
        space: &'a LinkSpace,
        _: &'a Selection,
        _: bool,
    ) -> BoxFuture<'a, Result<Selected>> {
        let path = space.origin_path().to_path_buf();
        Box::pin(async move {
            Ok(Selected {
                path: Some(path),
                items: Vec::new(),
            })
        })
    }

    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>> {
        let workspaces = self.workspaces.iter().cloned().map(Space::from);
        let spaces = workspaces.chain(self.chats.iter().cloned()).collect();
        Box::pin(async { Ok(spaces) })
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        let id = selector.given_id().context(NOT_RECORDED);
        Box::pin(async move { self.workspace_by_id(id?).await })
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        let found = self.workspaces.iter().find(|workspace| workspace.id == *id);
        let workspace = found.cloned().context(NOT_RECORDED);
        Box::pin(async { workspace })
    }

    fn workspace_in<'a>(
        &'a self,
        id: &'a SpaceId,
        _: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>> {
        self.workspace_by_id(id)
    }

    fn workspaces_within<'a>(
        &'a self,
        root: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>> {
        Absent.workspaces_within(root)
    }

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        let verified = self.ensure_in_place(&workspace.id);
        Box::pin(async { verified })
    }

    fn branch_owner<'a>(
        &'a self,
        id: &'a RepositoryId,
        branch: &'a BranchName,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        let owner = (self.workspaces.iter())
            .find(|workspace| workspace.repository_id() == id && workspace.branch() == Some(branch))
            .map(|workspace| workspace.id.clone());
        Box::pin(async { Ok(owner) })
    }

    fn available_branch<'a>(
        &'a self,
        id: &'a RepositoryId,
        name: &'a str,
        reserved: &'a [BranchName],
    ) -> BoxFuture<'a, Result<BranchName>> {
        Absent.available_branch(id, name, reserved)
    }

    fn pull_workspace<'a>(
        &'a self,
        _: &'a RepositoryId,
        _: &'a ItemRef,
        _: PullNumber,
    ) -> BoxFuture<'a, Result<Option<Workspace>>> {
        Box::pin(async { Ok(None) })
    }
}
