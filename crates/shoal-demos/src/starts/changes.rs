use anyhow::{Result, bail};
use shoal_store::watches::{Interest, Watch};
use tokio::sync::watch;

use crate::{Demos, time::UnixTime};

/// The request's answer holds the sender, whose drop says the client hung up.
pub type Client = watch::Receiver<()>;

pub(super) struct Changes {
    records: Watch,
    client: Client,
}

impl Changes {
    /// Call this before the first read, so a change during any read wakes the
    /// next wait.
    pub(super) fn of(demos: &Demos, interest: Interest, client: Client) -> Self {
        Self {
            records: demos.store.watch_records([interest]),
            client,
        }
    }

    pub(super) async fn wait(&mut self) -> Result<()> {
        tokio::select! {
            _ = self.records.changed() => Ok(()),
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
