//! Shoal's posts, which go into the fixture's records.
use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::item_numbers::ItemNumber;

use super::Recorded;
use crate::daemon::Threads;
use crate::model::Workspace;

impl Threads for Recorded {
    fn review_threads_changed<'a>(&'a self, _workspace: &'a Workspace) -> BoxFuture<'a, ()> {
        self.threads_changed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }

    fn post_in_thread<'a>(
        &'a self,
        caller: &'a Caller,
        thread: ItemNumber,
        text: String,
    ) -> BoxFuture<'a, Result<()>> {
        let answered = caller
            .access
            .answer()
            .expect("Shoal posts for an answer run");
        self.answered
            .send_modify(|posts| posts.push((answered, text.clone())));
        if self.answer_fails.load(Ordering::SeqCst) {
            return Box::pin(async { bail!("the thread is too long") });
        }
        self.records.post_as_shoal(thread, &text);
        Box::pin(async { Ok(()) })
    }
}
