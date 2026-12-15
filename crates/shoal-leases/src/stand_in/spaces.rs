//! The fixture's one workspace, and the other spaces a test records.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::{
    daemon::Spaces,
    model::{Space, Workspace},
};

impl Spaces for Recorded {
    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(async move {
            let selected = *selector == SpaceSelector::id(&self.workspace.id);
            selected
                .then(|| self.workspace.clone())
                .with_context(|| format!("no workspace {selector}"))
        })
    }

    /// The workspace, or a copy of it under the ID of another recorded
    /// space.
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        let other = (self.spaces.lock().unwrap().iter())
            .find(|id| *selector == SpaceSelector::id(id))
            .cloned();
        Box::pin(async move {
            let Some(id) = other else {
                return Ok(self.workspace(selector).await?.into());
            };
            let mut space: Space = self.workspace.clone().into();
            space.id = id;
            Ok(space)
        })
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(async move { self.workspace(&SpaceSelector::id(id)).await })
    }

    fn touch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, ()> {
        self.touched.lock().unwrap().push(id.clone());
        Box::pin(async {})
    }

    fn fail_setup<'a>(&'a self, id: &'a SpaceId, message: String) -> BoxFuture<'a, Result<()>> {
        Absent.fail_setup(id, message)
    }

    fn require_taking_work<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
