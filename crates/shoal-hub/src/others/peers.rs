use anyhow::{Context as _, Result, anyhow};
use shoal_protocol::subscriptions::catch_up::{CatchUp, RecordNews};
use tokio::sync::mpsc;

use crate::{
    messages::{Messages, write_message},
    replica::Follower,
    streams::{Incoming, Outgoing},
    time::UnixTime,
};

/// The hub, as this machine follows its rows.
pub(super) trait Peer: Send {
    /// Cancelling it loses nothing.
    fn news(&mut self) -> impl Future<Output = Result<RecordNews>> + Send;

    fn ask(&mut self, catch_up: CatchUp) -> impl Future<Output = Result<()>> + Send;

    /// When this machine last heard from the hub.
    fn heard(&self) -> UnixTime;
}

/// The hub at the other end of this machine's link.
pub(super) struct LinkPeer {
    news: Messages,
    catch_ups: Outgoing,
}

impl LinkPeer {
    pub(super) fn new((incoming, catch_ups): (Incoming, Outgoing)) -> Self {
        Self {
            news: Messages::new(incoming),
            catch_ups,
        }
    }
}

impl Peer for LinkPeer {
    async fn news(&mut self) -> Result<RecordNews> {
        let news = self.news.next().await?;
        news.context("the hub ended the stream of the other machines' records")
    }

    async fn ask(&mut self, catch_up: CatchUp) -> Result<()> {
        write_message(&mut self.catch_ups, &catch_up).await
    }

    fn heard(&self) -> UnixTime {
        self.news.heard()
    }
}

/// The hub on this machine.
pub(super) struct RowsPeer {
    news: mpsc::Receiver<RecordNews>,
    catch_ups: mpsc::UnboundedSender<CatchUp>,
}

/// This machine as the hub's follower.
pub(super) struct OwnFollower {
    news: mpsc::Sender<RecordNews>,
    catch_ups: mpsc::UnboundedReceiver<CatchUp>,
}

/// The two ends of the hub's own daemon following its rows. The hub waits
/// for each piece of news to be taken, while a catch-up never waits, so
/// neither end waits for the other.
pub(super) fn within() -> (OwnFollower, RowsPeer) {
    let (to_follower, news) = mpsc::channel(1);
    let (to_hub, catch_ups) = mpsc::unbounded_channel();
    let follower = OwnFollower {
        news: to_follower,
        catch_ups,
    };
    let peer = RowsPeer {
        news,
        catch_ups: to_hub,
    };
    (follower, peer)
}

impl Peer for RowsPeer {
    async fn news(&mut self) -> Result<RecordNews> {
        (self.news.recv().await).context("the hub stopped serving its own rows")
    }

    async fn ask(&mut self, catch_up: CatchUp) -> Result<()> {
        let asked = self.catch_ups.send(catch_up);
        asked.map_err(|_| anyhow!("the hub stopped serving its own rows"))
    }

    fn heard(&self) -> UnixTime {
        UnixTime::now()
    }
}

impl Follower for OwnFollower {
    async fn catch_up(&mut self) -> Result<Option<CatchUp>> {
        Ok(self.catch_ups.recv().await)
    }

    async fn send(&mut self, news: RecordNews) -> Result<()> {
        let sent = self.news.send(news).await;
        sent.map_err(|_| anyhow!("this machine stopped following the hub's rows"))
    }
}
