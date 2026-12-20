use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Wake, Waker};

use crate::watches::{Changes, Watch};

#[derive(Default)]
pub struct Wakes(AtomicUsize);

impl Wakes {
    pub fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

pub struct Waiting<'a> {
    _wait: Pin<Box<dyn Future<Output = Changes> + Send + 'a>>,
    wakes: Arc<Wakes>,
}

impl Waiting<'_> {
    pub fn wakes(&self) -> usize {
        self.wakes.count()
    }
}

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn poll_pending(future: Pin<&mut impl Future>) -> Arc<Wakes> {
    let wakes = Arc::new(Wakes::default());
    let waker = Waker::from(wakes.clone());
    assert!(future.poll(&mut Context::from_waker(&waker)).is_pending());
    wakes
}

pub fn wait(watch: &mut Watch) -> Waiting<'_> {
    let mut wait = Box::pin(watch.changed());
    let wakes = poll_pending(wait.as_mut());
    Waiting { _wait: wait, wakes }
}

/// Every commit that changes a record, for a test that waits for a
/// condition no narrower watch names. A daemon loop watches only its
/// inputs instead.
pub struct Commits(tokio::sync::broadcast::Receiver<Arc<crate::Batch>>);

impl Commits {
    /// Subscribe before the first check of the condition, so a commit
    /// between the check and the wait still wakes it.
    pub fn new(store: &crate::Store) -> Self {
        Self(store.batches())
    }

    /// Wait for the next commit, or return at once after missed ones.
    pub async fn next(&mut self) {
        use tokio::sync::broadcast::error::RecvError;
        match self.0.recv().await {
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => panic!("the store closed"),
        }
    }
}
