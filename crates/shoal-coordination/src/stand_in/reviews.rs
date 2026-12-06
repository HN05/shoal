//! The local reviews, for the tests of findings' threads.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::daemon::Reviews;

/// A reviewer that counts the times it was woken to answer posts.
#[derive(Default)]
pub(crate) struct Reviewer {
    pub(crate) woken: Arc<AtomicUsize>,
}

impl Reviews for Reviewer {
    fn answer_posts(&self) {
        self.woken.fetch_add(1, Ordering::Relaxed);
    }
}
