//! The spaces a test records.
use std::sync::atomic::Ordering;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::{Space, Workspace},
    space_names::SpaceSelector,
};

use super::Recorded;
use crate::daemon::Spaces;

impl Spaces for Recorded {
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<Space>>> {
        if self.spaces_fail.load(Ordering::SeqCst) {
            return Box::pin(async { Err(anyhow::anyhow!("the spaces cannot be read")) });
        }
        let spaces = self.spaces.lock().unwrap().clone();
        Box::pin(async move { Ok(spaces) })
    }

    fn workspace_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Workspace>> {
        Absent.workspace_by_id(id)
    }

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Absent.space_by_id(id)
    }

    /// A selector by ID names that space.
    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        Box::pin(async move {
            (selector.given_id().cloned()).ok_or_else(|| anyhow::anyhow!("no space {selector}"))
        })
    }
}
