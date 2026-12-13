use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::profile::{self, Kind, Source};
use shoal_store::Write;
use tokio::sync::watch;
use tokio::time::{Duration, Instant};

use super::{Claim, ClaimKind, Claims, Wanted, records};

impl Claims {
    /// Take `wanted` once no conflicting claim holds any of its subjects.
    /// The wait subscribes to the releases before each attempt, so one
    /// released in between still wakes it.
    pub async fn take(&self, wanted: Wanted) -> Result<Claim> {
        let (kind, mut waited) = (wanted.kind, Duration::ZERO);
        let mut released = self.signals.watch_claims();
        loop {
            released.borrow_and_update();
            if let Some(claim) = self.try_take(wanted.clone()).await? {
                count_wait(kind, waited);
                return Ok(claim);
            }
            waited += wait_for_release(&mut released).await;
        }
    }

    /// Run `operation` in a write transaction once no claim that conflicts
    /// with `wanted` holds any of its subjects, for a decision that fits in
    /// that one transaction and so needs no claim of its own. The
    /// transaction reads the claims, and hands `operation` back when one
    /// holds them, and the wait subscribes to their releases before each
    /// attempt.
    pub async fn write_unclaimed<T, F>(&self, wanted: Wanted, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    {
        let (kind, mut waited) = (wanted.kind, Duration::ZERO);
        let (wanted, mut operation) = (Arc::new(wanted), operation);
        let mut released = self.signals.watch_claims();
        loop {
            released.borrow_and_update();
            let unclaimed = wanted.clone();
            let written = (self.store)
                .write(
                    move |tx| match records::conflicts(&tx.state(), &unclaimed) {
                        true => Ok(Err(operation)),
                        false => operation(tx).map(Ok),
                    },
                )
                .await?;
            match written {
                Ok(written) => {
                    count_wait(kind, waited);
                    return Ok(written);
                }
                Err(unwritten) => operation = unwritten,
            }
            #[cfg(any(test, feature = "test-support"))]
            self.refused.notify_one();
            waited += wait_for_release(&mut released).await;
        }
    }
}

/// Wait until a claim is released, returning how long that took.
async fn wait_for_release(released: &mut watch::Receiver<u64>) -> Duration {
    let started = Instant::now();
    // The sender lives as long as the signals that gave the receiver.
    let _ = released.changed().await;
    started.elapsed()
}

/// Count `waited`, the time a caller waited for a claim of `kind` to be
/// released, as a step of its task's unit of work, as a gate's wait counts.
fn count_wait(kind: ClaimKind, waited: Duration) {
    profile::step(Kind::GateWait, waited, || Source::Named(kind.as_str()));
}
