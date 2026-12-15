use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Wake, Waker};

use crate::watches::{Changes, Watch};

#[derive(Default)]
struct Wakes(AtomicUsize);

pub struct Waiting<'a> {
    _wait: Pin<Box<dyn Future<Output = Changes> + Send + 'a>>,
    wakes: Arc<Wakes>,
}

impl Waiting<'_> {
    pub fn wakes(&self) -> usize {
        self.wakes.0.load(Ordering::Relaxed)
    }
}

impl Wake for Wakes {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn wait(watch: &mut Watch) -> Waiting<'_> {
    let wakes = Arc::new(Wakes::default());
    let waker = Waker::from(wakes.clone());
    let mut wait = Box::pin(watch.changed());
    assert_eq!(
        wait.as_mut().poll(&mut Context::from_waker(&waker)),
        std::task::Poll::Pending
    );
    Waiting { _wait: wait, wakes }
}
