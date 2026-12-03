//! The hand-overs of converted spaces' agents, one at a time. A stop within
//! them, such as a relocation's removal makes of the agents of the spaces
//! below it, says so in its request and takes them no more. Whatever takes
//! both these and a repository's gates, such as a conversion, a
//! repository's removal or a repair, takes these first.
use std::future::Future;

#[derive(Default)]
pub struct Handovers {
    held: tokio::sync::Mutex<()>,
    /// Notified when a hold waits for another, which tests synchronize on.
    #[cfg(any(test, feature = "test-support"))]
    waiting: tokio::sync::Notify,
}

impl Handovers {
    pub async fn hold<F: Future>(&self, work: F) -> F::Output {
        let _held = match self.held.try_lock() {
            Ok(held) => held,
            Err(_) => {
                #[cfg(any(test, feature = "test-support"))]
                self.waiting.notify_one();
                self.held.lock().await
            }
        };
        work.await
    }

    /// Returns once a hold has waited for another.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn waited(&self) {
        self.waiting.notified().await;
    }
}
