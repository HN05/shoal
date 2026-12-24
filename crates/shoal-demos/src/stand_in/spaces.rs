use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::{NOT_HERE, Recorded};
use crate::{daemon::Spaces, model::Space};

impl Spaces for Recorded {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        let space = (selector.given_id())
            .and_then(|id| self.find(id))
            .with_context(|| format!("{NOT_HERE}: {selector}"));
        Box::pin(async { space })
    }

    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        let space = self.space(selector);
        Box::pin(async { Ok(space.await?.id) })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        let space = self.find(id);
        Box::pin(async { Ok(space) })
    }
}
