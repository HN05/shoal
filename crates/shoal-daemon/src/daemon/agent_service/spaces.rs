//! The spaces agents run in.
use crate::agent::Agent;
use crate::daemon::Manager;
use crate::model::QueueRequest;
use crate::model::Space;
use crate::model::Workspace;
use crate::model::WorkspaceUsage;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Spaces;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::{
    priority::Priority,
    space_names::{SpaceName, SpaceSelector},
};
use std::path::PathBuf;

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

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space_by_id(id))
    }

    fn space_environment<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<std::collections::BTreeMap<String, String>>> {
        Box::pin(async move {
            let selector = SpaceSelector::id(id);
            self.spaces.space_environment(self, &selector).await
        })
    }

    fn space_exists<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.spaces.space_exists(id))
    }

    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>> {
        Box::pin(self.spaces.present_spaces(self))
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace(selector))
    }

    fn written_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.written_workspace(id, worktree))
    }

    fn prepared_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.prepared_workspace(id, worktree))
    }

    fn workspace_paths(&self) -> BoxFuture<'_, Result<Vec<PathBuf>>> {
        Box::pin(async {
            let workspaces = self.spaces.list_workspaces().await?;
            Ok((workspaces.into_iter())
                .map(|workspace| workspace.repository.worktree.path)
                .collect())
        })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(self.spaces.find_space(id))
    }

    fn rename_space<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, Result<Option<SpaceName>>> {
        Box::pin(async move {
            let selector = SpaceSelector::id(id);
            let renamed = self.spaces.rename_space(&selector, name).await?;
            Ok(renamed.previous_name)
        })
    }

    fn agent_of<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Agent>>> {
        Box::pin(self.spaces.agent_of(id))
    }

    fn launch_priority<'a>(
        &'a self,
        request: &'a QueueRequest,
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<Priority>>> {
        Box::pin(self.spaces.launch_priority(self, request, repository))
    }

    fn touch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.touch(id))
    }

    fn workspace_usage(&self, id: &SpaceId) -> Option<WorkspaceUsage> {
        self.spaces.workspace_usage(id)
    }
}
