use anyhow::{Result, bail};
use tokio::sync::watch;

use crate::{Demos, time::UnixTime};

/// The request's answer holds the sender, whose drop says the client hung up.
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

    /// Call this before reading, so a change during the read wakes the next
    /// wait.
    pub(super) fn mark_seen(&mut self) {
        self.store.borrow_and_update();
    }

    pub(super) async fn wait(&mut self) -> Result<()> {
        tokio::select! {
            _ = self.store.changed() => Ok(()),
            () = hung_up(&mut self.client) => bail!("the client hung up"),
        }
    }

    pub(super) async fn wait_until(&mut self, until: UnixTime) -> Result<()> {
        let left = until.duration_since(UnixTime::now());
        tokio::select! {
            result = self.wait() => result,
            () = tokio::time::sleep(left) => Ok(()),
        }
    }
}

pub(super) async fn hung_up(client: &mut Client) {
    while client.changed().await.is_ok() {}
}
