//! What wakes a request that waits for its start: a change to the store,
//! where starts move on; and what ends its wait: its client's hangup.
use anyhow::{Result, bail};
use tokio::sync::watch;

use crate::{Demos, time::UnixTime};

/// What tells a start its client hung up: the sender of this channel,
/// which the request's answer holds, drops.
pub type Client = watch::Receiver<()>;

pub(super) struct Changes {
    store: watch::Receiver<()>,
    client: Client,
}

impl Changes {
    pub(super) fn of(demos: &Demos, client: Client) -> Self {
        Self {
            store: demos.store.watch_changes(),
            client,
        }
    }

    /// Note that the request read everything changed so far; it calls this
    /// before it reads, so a change while it reads wakes its next wait.
    pub(super) fn mark_seen(&mut self) {
        self.store.borrow_and_update();
    }

    /// Wait for a change; fails once the client hung up.
    pub(super) async fn wait(&mut self) -> Result<()> {
        tokio::select! {
            _ = self.store.changed() => Ok(()),
            () = hung_up(&mut self.client) => bail!("the client hung up"),
        }
    }

    /// [`Self::wait`], or until `until`.
    pub(super) async fn wait_until(&mut self, until: UnixTime) -> Result<()> {
        let left = until.duration_since(UnixTime::now());
        tokio::select! {
            result = self.wait() => result,
            () = tokio::time::sleep(left) => Ok(()),
        }
    }
}

/// Wait until the client hangs up.
pub(super) async fn hung_up(client: &mut Client) {
    while client.changed().await.is_ok() {}
}
