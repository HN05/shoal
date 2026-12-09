//! The fixture's one workspace, while it exists.
use std::sync::atomic::Ordering;

use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Spaces;
use crate::model::Space;

impl Spaces for Recorded {
    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(async move {
            let gone = self.space_gone.load(Ordering::SeqCst);
            let found = (*id == self.workspace.id && !gone).then(|| self.workspace.clone().into());
            found.with_context(|| format!("no space {id}"))
        })
    }
}
