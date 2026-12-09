//! The issues and PRs linked to the workspace.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::views::Viewed;

use super::Recorded;
use crate::daemon::Links;

impl Links for Recorded {
    fn view_items<'a>(&'a self, _id: &'a SpaceId) -> BoxFuture<'a, Result<Viewed>> {
        Box::pin(async {
            Ok(Viewed {
                items: Vec::new(),
                views: Vec::new(),
                workers: Vec::new(),
            })
        })
    }
}
