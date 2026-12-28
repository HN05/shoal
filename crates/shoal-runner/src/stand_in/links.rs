use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Links;

impl Links for Recorded {
    fn queue_rerun<'a>(
        &'a self,
        id: &'a SpaceId,
        followed: String,
        _message: String,
    ) -> BoxFuture<'a, Result<()>> {
        self.reruns.lock().unwrap().push((id.clone(), followed));
        Box::pin(async { Ok(()) })
    }
}
