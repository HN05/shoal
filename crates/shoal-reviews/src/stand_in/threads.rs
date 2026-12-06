//! What waits for the threads of reviews, which the fixture counts.
use std::sync::atomic::Ordering;

use futures_util::future::BoxFuture;

use super::Recorded;
use crate::daemon::Threads;
use crate::model::Workspace;

impl Threads for Recorded {
    fn review_threads_changed<'a>(&'a self, _workspace: &'a Workspace) -> BoxFuture<'a, ()> {
        self.threads_changed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }
}
