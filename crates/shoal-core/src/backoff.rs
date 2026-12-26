//! The waits between attempts at work that must succeed in the end, such as
//! a write the store refuses while the disk is full.
use std::{future::Future, time::Duration};

/// Waits that double from the first to the longest.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
    longest: Duration,
}

impl Backoff {
    pub const fn new(first: Duration, longest: Duration) -> Self {
        Self {
            next: first,
            longest,
        }
    }

    /// The wait before the next attempt.
    pub fn next_wait(&mut self) -> Duration {
        let wait = self.next;
        self.next = (wait.saturating_mul(2)).min(self.longest);
        wait
    }

    /// Run `attempt` until it succeeds, passing each failure to `failed`
    /// and waiting before the next attempt.
    pub async fn until_ok<E, F: Future<Output = Result<(), E>>>(
        mut self,
        mut attempt: impl FnMut() -> F,
        mut failed: impl FnMut(E),
    ) {
        while let Err(error) = attempt().await {
            failed(error);
            tokio::time::sleep(self.next_wait()).await;
        }
    }
}

#[cfg(test)]
mod tests;
