//! The local reviews, for the tests of findings' threads.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::threads::{Outcome, Thread};

use crate::daemon::{KeptFinding, Reviews};

/// A reviewer that counts the times it was woken to answer posts, in a
/// repository that keeps no false positives.
#[derive(Default)]
pub(crate) struct Reviewer {
    pub(crate) woken: Arc<AtomicUsize>,
}

impl Reviews for Reviewer {
    fn answer_posts(&self) {
        self.woken.fetch_add(1, Ordering::Relaxed);
    }

    fn keep_false_positive(
        &self,
        _: Thread,
        _: Option<Outcome>,
    ) -> BoxFuture<'_, Result<Option<Box<dyn KeptFinding + '_>>>> {
        Box::pin(async { Ok(None) })
    }
}
