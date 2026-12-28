use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::profile::{self, Kind, Source};
use shoal_store::Write;
use tokio::sync::watch;
use tokio::time::{Duration, Instant};

use super::{Claim, ClaimKind, Claims, Wanted, records};

impl Claims {
    pub async fn take(&self, wanted: Wanted) -> Result<Claim> {
        let (kind, mut waited) = (wanted.kind, Duration::ZERO);
        let mut released = self.signals.watch_claims();
        loop {
            released.borrow_and_update();
            if let Some(claim) = self.try_take(wanted.clone()).await? {
                count_wait(kind, waited);
                return Ok(claim);
            }
            waited += self.wait_for_retry(&wanted, &mut released).await;
        }
    }

    /// Use this for a decision that fits in one transaction and needs no
    /// claim of its own.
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
            match self.try_write_unclaimed(wanted.clone(), operation).await? {
                Ok(written) => {
                    count_wait(kind, waited);
                    return Ok(written);
                }
                Err(unwritten) => operation = unwritten,
            }
            #[cfg(any(test, feature = "test-support"))]
            self.refused.notify_one();
            waited += self.wait_for_retry(&wanted, &mut released).await;
        }
    }

    async fn try_write_unclaimed<T, F>(
        &self,
        wanted: Arc<Wanted>,
        operation: F,
    ) -> Result<Result<T, F>>
    where
        T: Send + 'static,
        F: FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    {
        self.store
            .write(move |tx| {
                if records::conflicts(&tx.state(), &wanted) {
                    return Ok(Err(operation));
                }
                operation(tx).map(Ok)
            })
            .await
    }

    async fn wait_for_retry(
        &self,
        wanted: &Wanted,
        released: &mut watch::Receiver<u64>,
    ) -> Duration {
        let started = Instant::now();
        let _waiting = self.shown_wait(wanted);
        loop {
            released.changed().await.expect("Claims holds the sender");
            if !records::conflicts(&self.store.state(), wanted) {
                return started.elapsed();
            }
            #[cfg(test)]
            self.skipped_retry.notify_one();
        }
    }
}

fn count_wait(kind: ClaimKind, waited: Duration) {
    profile::step(Kind::GateWait, waited, || Source::Named(kind.as_str()));
}
