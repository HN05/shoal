use std::sync::atomic::Ordering;

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_protocol::threads::{Outcome, Resolution, Sender, Thread};
use shoal_protocol::time::UnixTime;

use super::{Recorded, StandInRecords};
use crate::daemon::Threads;
use crate::model::Workspace;

impl Threads for Recorded {
    fn review_threads_changed<'a>(&'a self, _workspace: &'a Workspace) -> BoxFuture<'a, ()> {
        self.threads_changed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }

    fn post_for_user<'a>(
        &'a self,
        thread: &'a Thread,
        text: String,
    ) -> BoxFuture<'a, Result<Thread>> {
        Box::pin(async move {
            let current = self.change(thread, |_| {})?;
            anyhow::ensure!(current.is_open(), "thread {} is resolved", current.id);
            self.change(thread, |found| {
                let number = found.posts.iter().map(|post| post.number).max();
                let number = number.unwrap_or_default() + 1;
                let mut post = StandInRecords::shoal_post(i64::from(number), &text, Vec::new());
                (post.sender, post.side) = (Sender::User, None);
                found.posts.push(post);
            })
        })
    }

    fn dismiss<'a>(&'a self, thread: &'a Thread, by: String) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.change(thread, |found| {
                found.resolution = Some(Resolution {
                    outcome: Outcome::Dismissed { login: by },
                    by: Sender::User,
                    by_space: None,
                    resolved_at: UnixTime::from_seconds(3),
                });
            })?;
            Ok(())
        })
    }

    fn reopen<'a>(&'a self, thread: &'a Thread) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.change(thread, |found| found.resolution = None)?;
            Ok(())
        })
    }
}

impl Recorded {
    /// Make `change` to the record of `thread`; the thread after it.
    fn change(&self, thread: &Thread, change: impl FnOnce(&mut Thread)) -> Result<Thread> {
        let mut threads = self.records.threads.lock().unwrap();
        let found = (threads.iter_mut())
            .find(|found| found.id == thread.id)
            .context("no such thread")?;
        change(found);
        Ok(found.clone())
    }
}
