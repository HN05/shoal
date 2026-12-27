//! The spaces requests about items come from, their conflict checks,
//! published progress, leftover processes and memory use, as links reach
//! them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_links::{
    daemon::{Conflicts, Leftovers, Progress, Spaces, Usage},
    space::LinkSpace,
};
use shoal_protocol::processes::Leftover;

use crate::{
    daemon::Manager,
    forge::{
        items::{link::Selection, reference::ItemRef},
        numbers::PullNumber,
    },
    model::{ConflictCheck, Selected, Space, Workspace},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

impl Spaces for Manager {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space(selector))
    }

    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        Box::pin(self.spaces.select_space_id(selector))
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(self.spaces.find_space(id))
    }

    fn acting_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.acting_space(id))
    }

    fn verify_space<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.verify_space(self, space))
    }

    fn select_items<'a>(
        &'a self,
        space: &'a LinkSpace,
        selection: &'a Selection,
        elsewhere: bool,
    ) -> BoxFuture<'a, Result<Selected>> {
        Box::pin(self.spaces.select_items(self, space, selection, elsewhere))
    }

    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>> {
        Box::pin(self.spaces.present_spaces(self))
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace(selector))
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace_by_id(id))
    }

    fn workspace_in<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace_in(id, worktree))
    }

    fn workspaces_within<'a>(
        &'a self,
        root: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<Vec<Workspace>>> {
        Box::pin(self.spaces.list_workspaces_within(root))
    }

    fn verify_worktree<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.verify_worktree(self, workspace))
    }

    fn branch_owner<'a>(
        &'a self,
        id: &'a RepositoryId,
        branch: &'a BranchName,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(self.spaces.branch_owner_in(id, branch))
    }

    fn available_branch<'a>(
        &'a self,
        id: &'a RepositoryId,
        name: &'a str,
        reserved: &'a [BranchName],
    ) -> BoxFuture<'a, Result<BranchName>> {
        Box::pin(async move {
            let repository = self.repositories.repository(id).await?;
            (self.spaces)
                .available_branch_besides(&repository, name, reserved)
                .await
        })
    }

    fn pull_workspace<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: &'a ItemRef,
        number: PullNumber,
    ) -> BoxFuture<'a, Result<Option<Workspace>>> {
        Box::pin(self.spaces.pull_workspace(id, url, number))
    }
}

impl Conflicts for Manager {
    fn watched_conflicts<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        only_sensitive: bool,
    ) -> BoxFuture<'a, Result<Option<ConflictCheck>>> {
        Box::pin(
            self.spaces
                .watched_conflicts(self, selector, only_sensitive),
        )
    }
}

impl Progress for Manager {
    fn request_publication(&self, id: &SpaceId) {
        self.spaces.publications.request(id);
    }
}

impl Leftovers for Manager {
    fn undelivered_leftovers(&self, id: &SpaceId, room: usize) -> Result<Vec<Leftover>> {
        self.spaces.leftovers.undelivered(id, room)
    }
}

impl Usage for Manager {
    fn rise_after_call(&self, id: &SpaceId) -> Option<u64> {
        let now = tokio::time::Instant::now();
        (self.spaces.usage).with_workspaces(|usages| usages.rise_after_call(id, now))
    }
}
