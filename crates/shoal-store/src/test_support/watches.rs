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
