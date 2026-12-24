use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Located, Space, Workspace};
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::Spaces;

impl Recorded {
    fn selected(&self, selector: &SpaceSelector) -> Result<Space> {
        let spaces = self.0.spaces.lock().unwrap();
        let found = spaces.iter().find(|space| match selector {
            SpaceSelector::Id(id) => space.id == *id,
            SpaceSelector::Number(number) => space.number == *number,
            _ => false,
        });
        found
            .cloned()
            .with_context(|| format!("no recorded space: {selector}"))
    }

    fn elsewhere(&self, selector: &SpaceSelector) -> Option<Located> {
        let id = selector.given_id()?;
        let machine = self.0.elsewhere.lock().unwrap().get(id)?.clone();
        let listed = serde_json::json!({
            "machine": machine,
            "id": id,
            "number": 1,
            "name": id,
            "parent": SpaceId::ROOT,
            "status": "working",
            "reported_at": 0,
        });
        let member = serde_json::json!({
            "id": machine,
            "number": 1,
            "kind": "machine",
            "name": machine,
            "version": null,
            "joined_at": 0,
            "last_seen": null,
            "connected": true,
            "hub": false,
        });
        Some(Located::Elsewhere {
            space: serde_json::from_value(listed).unwrap(),
            machine: serde_json::from_value(member).unwrap(),
        })
    }
}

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
        let space = self
            .find(id)
            .with_context(|| format!("no recorded space: {id}"));
        Box::pin(async { space })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        let space = self.find(id);
        Box::pin(async { Ok(space) })
    }

    fn space_anywhere<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Located>> {
        let located = match self.elsewhere(selector) {
            Some(located) => Ok(located),
            None => (self.selected(selector)).map(|space| Located::Here(Box::new(space))),
        };
        Box::pin(async { located })
    }

    fn space_with_task_anywhere<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Located>> {
        self.space_anywhere(selector)
    }

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(async move {
            let spaces = self.0.spaces.lock().unwrap().clone();
            let Some(root) = root else {
                return Ok(spaces);
            };
            let root = root.clone();
            let below = shoal_store::tree::subtree(&self.0.store.state(), &root);
            Ok(spaces
                .into_iter()
                .filter(|space| below.contains(&space.id))
                .collect())
        })
    }

    fn being_removed(&self, space: &Space) -> bool {
        Absent.being_removed(space)
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        let workspace = self.selected(selector).and_then(|space| {
            (space.into_workspace()).map_err(|_| anyhow::anyhow!("{selector} is a chat"))
        });
        Box::pin(async { workspace })
    }

    fn list_workspaces(&self) -> BoxFuture<'_, Result<Vec<Workspace>>> {
        let spaces = self.0.spaces.lock().unwrap().clone();
        let workspaces = spaces
            .into_iter()
            .filter_map(|space| space.into_workspace().ok())
            .collect();
        Box::pin(async { Ok(workspaces) })
    }

    fn read_spaces<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        let read = (self.find(id).into_iter())
            .flat_map(|space| space.accesses)
            .filter(|access| access.access == shoal_protocol::model::Access::Read)
            .flat_map(|access| access.writers)
            .map(|writer| writer.id)
            .collect();
        Box::pin(async { Ok(read) })
    }

    fn worktree_accesses<'a>(
        &'a self,
        worktree: &'a shoal_ids::worktree_ids::WorktreeId,
    ) -> BoxFuture<'a, Result<Vec<shoal_daemon_base::callers::reach::worktrees::SpaceAccess>>> {
        let spaces = self.0.spaces.lock().unwrap().clone();
        let accesses = (spaces.into_iter())
            .flat_map(|space| {
                let id = space.id;
                (space.accesses.into_iter())
                    .filter(|access| access.worktree.id == *worktree)
                    .map(
                        move |access| shoal_daemon_base::callers::reach::worktrees::SpaceAccess {
                            space: id.clone(),
                            access: access.access,
                            hold: access.hold.is_some(),
                        },
                    )
            })
            .collect();
        Box::pin(async { Ok(accesses) })
    }
}
