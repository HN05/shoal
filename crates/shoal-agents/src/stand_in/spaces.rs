//! The spaces a test records.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use std::path::PathBuf;

use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::agent::Agent;
use shoal_protocol::model::{QueueRequest, Space, Workspace, WorkspaceUsage};
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

use super::{NOT_HERE, Recorded};
use crate::daemon::Spaces;

impl Spaces for Recorded {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        let space = self.selected(selector);
        Box::pin(async { space })
    }

    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        let space = self.selected(selector);
        Box::pin(async { Ok(space?.id) })
    }

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        let space = self.find(id).with_context(|| format!("{NOT_HERE}: {id}"));
        Box::pin(async { space })
    }

    fn space_environment<'a>(
        &'a self,
        _: &'a SpaceId,
    ) -> BoxFuture<'a, Result<std::collections::BTreeMap<String, String>>> {
        let fails = (self.fail_space_environment).load(std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            anyhow::ensure!(!fails, "the space's variables are unreadable");
            Ok(std::collections::BTreeMap::new())
        })
    }

    fn space_exists<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        let exists = self.find(id).is_some();
        Box::pin(async move { Ok(exists) })
    }

    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>> {
        let spaces = self.spaces.lock().unwrap().clone();
        Box::pin(async { Ok(spaces) })
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        let workspace = self.selected(selector).and_then(|space| {
            let Ok(workspace) = space.into_workspace() else {
                anyhow::bail!("{selector} is a chat");
            };
            Ok(workspace)
        });
        Box::pin(async { workspace })
    }

    /// The fixture's spaces write only the worktree they work in.
    fn written_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>> {
        let workspace = (self.find(id))
            .and_then(|space| space.into_workspace().ok())
            .filter(|workspace| workspace.repository.worktree.id == *worktree)
            .with_context(|| format!("{id} does not reach worktree {worktree}"));
        Box::pin(async { workspace })
    }

    /// The fixture has no replicas.
    fn prepared_workspace<'a>(
        &'a self,
        id: &'a SpaceId,
        worktree: &'a WorktreeId,
    ) -> BoxFuture<'a, Result<Workspace>> {
        self.written_workspace(id, worktree)
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        let space = self.find(id);
        Box::pin(async { Ok(space) })
    }

    fn rename_space<'a>(
        &'a self,
        id: &'a SpaceId,
        name: &'a SpaceName,
    ) -> BoxFuture<'a, Result<Option<SpaceName>>> {
        let mut spaces = self.spaces.lock().unwrap();
        let renamed = (spaces.iter_mut().find(|space| space.id == *id))
            .map(|space| std::mem::replace(&mut space.name, name.clone()));
        let renamed = renamed.ok_or_else(|| anyhow::anyhow!("no space {id}"));
        Box::pin(async { renamed.map(Some) })
    }

    /// No worktrees for overload protection to sample the disk of.
    fn workspace_paths(&self) -> BoxFuture<'_, Result<Vec<PathBuf>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// No agent recorded: the tests track their agents in the service.
    fn agent_of<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<Agent>>> {
        Box::pin(async { Ok(None) })
    }

    /// No priority of the space's own, so a launch takes its mode's.
    fn launch_priority<'a>(
        &'a self,
        _: &'a QueueRequest,
        _: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<Priority>>> {
        Box::pin(async { Ok(None) })
    }

    fn touch<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// No usage sampled, so overload protection ranks by state alone.
    fn workspace_usage(&self, _: &SpaceId) -> Option<WorkspaceUsage> {
        None
    }
}
