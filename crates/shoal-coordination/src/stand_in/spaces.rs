//! The spaces the fixture records.
use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{Located, Space, SpaceKind, SpaceTarget, Workspace};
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
}

impl Spaces for Recorded {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        let space = self.selected(selector);
        Box::pin(async { space })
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

    /// Only the recorded spaces, all of them on this machine.
    fn space_anywhere<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Located>> {
        let space = self.selected(selector);
        Box::pin(async { Ok(Located::Here(Box::new(space?))) })
    }

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(async move {
            let spaces = self.0.spaces.lock().unwrap().clone();
            let Some(root) = root else {
                return Ok(spaces);
            };
            let root = root.clone();
            let below = (self.0.store)
                .read(move |db| shoal_store::tree::subtree(db, &root))
                .await?;
            Ok(spaces
                .into_iter()
                .filter(|space| below.contains(&space.id))
                .collect())
        })
    }

    fn find_spaces<'a>(
        &'a self,
        target: &'a SpaceTarget,
        among: Vec<Space>,
    ) -> BoxFuture<'a, Result<Vec<Space>>> {
        Absent.find_spaces(target, among)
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

    fn find_workspace<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Workspace>>> {
        let workspace = self.find(id).and_then(|space| space.into_workspace().ok());
        Box::pin(async { Ok(workspace) })
    }

    fn list_workspaces(&self) -> BoxFuture<'_, Result<Vec<Workspace>>> {
        let spaces = self.0.spaces.lock().unwrap().clone();
        let workspaces = spaces
            .into_iter()
            .filter_map(|space| space.into_workspace().ok())
            .collect();
        Box::pin(async { Ok(workspaces) })
    }

    fn chat_home<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        let home = (self.find(id))
            .filter(|space| space.kind() == SpaceKind::Chat)
            .and_then(|chat| Some(chat.workdir.workspace()?.id.clone()));
        Box::pin(async { Ok(home) })
    }
}
