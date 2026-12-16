use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::threads::Thread;

use crate::daemon::Threads;

pub(super) struct NoThreads;

impl Threads for NoThreads {
    fn apply_change(
        &self,
        id: shoal_protocol::hub::notices::NoticeId,
        opener: shoal_ids::space_ids::SpaceId,
        change: shoal_protocol::hub::notices::ThreadChange,
    ) -> BoxFuture<'_, Result<()>> {
        shoal_daemon_base::Absent.apply_change(id, opener, change)
    }

    fn open_threads(&self) -> BoxFuture<'_, Result<Vec<Thread>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}
