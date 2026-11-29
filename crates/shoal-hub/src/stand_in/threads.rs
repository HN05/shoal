//! A machine with no open thread.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::threads::Thread;

use crate::daemon::Threads;

/// No thread here is open.
pub(super) struct NoThreads;

impl Threads for NoThreads {
    fn open_threads(&self) -> BoxFuture<'_, Result<Vec<Thread>>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}
