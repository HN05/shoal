//! The open issues and PRs the hub's machine reads for its members, which
//! [open items](../../../docs/design/links.md#open-items) describes.
use std::sync::Arc;

use anyhow::{Result, bail};
use shoal_daemon_base::open_items::Sink;
use shoal_protocol::{hub::link::Call, open_items::OpenItems};

use crate::{
    Hub,
    daemon::Daemon,
    membership,
    messages::{Messages, write_message},
    streams::Outgoing,
};

impl Hub {
    /// Whether this machine reads open items through the hub: it is
    /// joined to one, and not the hub itself.
    pub async fn reads_open_items_through_hub(&self, daemon: &dyn Daemon) -> Result<bool> {
        if self.is_hub(daemon) {
            return Ok(false);
        }
        Ok(self.store.read(membership::load).await?.is_some())
    }

    /// Take the open items of the repository whose origin is `origin`, as
    /// the hub's machine reads them, into `sink` until the hub ends the
    /// stream or the link closes.
    pub async fn follow_open_items(&self, origin: &str, sink: &Sink) -> Result<()> {
        let origin = origin.to_owned();
        let calls = self.hub_calls().await?;
        let incoming = (calls.stream(|stream| Call::FollowOpenItems { origin, stream })).await?;
        let mut messages = Messages::new(incoming);
        while let Some(items) = messages.next::<OpenItems>().await? {
            sink.take(items);
        }
        bail!("the hub ended the stream of open items")
    }

    /// As the hub: write the open items of the repository whose origin is
    /// `origin` on `out`, the last read at once and then each change, for
    /// as long as the member reads them. This machine reads them while it
    /// writes.
    pub(crate) fn serve_open_items(daemon: Arc<dyn Daemon>, origin: String, mut out: Outgoing) {
        tokio::spawn(async move {
            let served = async {
                let mut following = daemon.open_items().follow_open_items(&origin);
                loop {
                    write_message(&mut out, &following.current()).await?;
                    tokio::select! {
                        changed = following.changed() => changed?,
                        () = out.closed() => return anyhow::Ok(()),
                    }
                }
            };
            let served = served.await;
            out.end(served.err().map(|error| format!("{error:#}")))
                .await;
        });
    }
}
