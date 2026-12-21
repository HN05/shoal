use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::reach::Question;

use super::Recorded;
use crate::daemon::Scope;

impl Scope for Recorded {
    fn reaches<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move { Ok(self.reached.lock().unwrap().contains(&question)) })
    }
}
