//! The spaces a test records.
use anyhow::{Context, Result};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Space, space_names::SpaceSelector};

use super::Recorded;
use crate::daemon::Spaces;

impl Recorded {
    /// The recorded space `selector` names.
    fn recorded(&self, selector: &SpaceSelector) -> Option<Space> {
        let spaces = self.spaces.lock().unwrap();
        (spaces.iter())
            .find(|space| *selector == SpaceSelector::id(&space.id))
            .cloned()
    }
}

impl Spaces for Recorded {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        let space = self.recorded(selector);
        Box::pin(async move { space.with_context(|| format!("no space {selector}")) })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        let space = self.recorded(&SpaceSelector::id(id));
        Box::pin(async { Ok(space) })
    }
}
