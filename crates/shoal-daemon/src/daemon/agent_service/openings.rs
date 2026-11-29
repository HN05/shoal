//! What opens a workspace for an agent the queue admits.
use crate::daemon::Manager;
use crate::model::OpenedWorkspace;
use crate::model::Space;
use crate::model::Workspace;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Openings;
use shoal_protocol::space_names::SpaceSelector;

impl Openings for Manager {
    fn reopen_workspace<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<OpenedWorkspace>> {
        Box::pin(self.spaces.reopen_workspace(self, selector))
    }

    fn refresh_admitted<'a>(&'a self, workspace: &'a Workspace) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.refresh_admitted(self, workspace))
    }

    fn tell_start_warnings<'a>(
        &'a self,
        space: &'a Space,
        warnings: &'a [String],
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.tell_start_warnings(self, space, warnings))
    }
}
