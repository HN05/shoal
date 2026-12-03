//! How this machine keeps the open issues and PRs its subscriptions, and
//! as the hub its members, follow up to date, which
//! [open items](../../../../docs/design/links.md#open-items) describes.
use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_core::config::forges::Whose;
use shoal_daemon_base::open_items::{Feed, Sink};
use shoal_forge::items::list::ListRequests as _;
use shoal_protocol::{
    forge::items::{item::Item, link::ItemKind, list::Search},
    time::UnixTime,
};

use super::Manager;

/// How often a followed repository's open items are read again, as linked
/// items are polled.
const POLL: Duration = Duration::from_secs(30);

/// How long a machine waits to follow the hub's read again once the
/// follow ended, as when its link to the hub closed.
const HUB_RETRY: Duration = Duration::from_secs(5);

impl Feed for Manager {
    fn feed(self: Arc<Self>, origin: String, sink: Sink) -> BoxFuture<'static, ()> {
        Box::pin(async move { self.keep_reading_open_items(&origin, &sink).await })
    }
}

impl Manager {
    /// Keep `sink` up to date with the open items of the repository whose
    /// origin is `origin` until the feed is dropped: through the hub on a
    /// machine joined to one, else from the forge, again after each
    /// [`POLL`]. A machine whose hub cannot be reached waits for it, since
    /// only the hub reads.
    async fn keep_reading_open_items(&self, origin: &str, sink: &Sink) {
        loop {
            match self.hub.reads_open_items_through_hub(self).await {
                Ok(true) => {
                    let followed = self.hub.follow_open_items(origin, sink).await;
                    if let Err(error) = followed {
                        sink.failed(format!("could not follow the hub's read: {error:#}"));
                    }
                    tokio::time::sleep(HUB_RETRY).await;
                }
                Ok(false) => {
                    match self
                        .slow_record
                        .pass("open items", self.read_open_items(origin))
                        .await
                    {
                        Ok(items) => sink.read(items, UnixTime::now()),
                        Err(error) => sink.failed(format!("{error:#}")),
                    }
                    tokio::time::sleep(POLL).await;
                }
                Err(error) => {
                    sink.failed(format!("{error:#}"));
                    tokio::time::sleep(POLL).await;
                }
            }
        }
    }

    /// The open issues, then the open PRs, of the repository whose origin is
    /// `origin`, read with the user's logins. A read without a token for
    /// its host goes out anonymously, and its failure names the setting.
    async fn read_open_items(&self, origin: &str) -> Result<Vec<Item>> {
        let forge = self.forges.forge(origin).await?;
        let account = self.forges.user_account();
        let search = Search::every_open();
        let read = async {
            let mut items = forge.list(&account, ItemKind::Issue, &search).await?;
            items.extend(forge.list(&account, ItemKind::Pr, &search).await?);
            anyhow::Ok(items)
        };
        match account.has_login(&forge) {
            true => read.await,
            false => read.await.context(Whose::User.missing()(&forge.host)),
        }
    }
}
