use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::Recorded;
use crate::daemon::{Agents, Stalled};

impl Agents for Recorded {
    fn stalled<'a>(
        &'a self,
        _: &'a SpaceId,
        _: UnixTime,
    ) -> BoxFuture<'a, Result<Option<Stalled>>> {
        Box::pin(async { Ok(*self.stalled.lock().unwrap()) })
    }
}
