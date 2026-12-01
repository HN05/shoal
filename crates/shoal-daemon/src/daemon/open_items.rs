//! How this machine keeps the open issues and PRs its subscriptions follow
//! up to date, which
//! [open items](../../../../docs/design/links.md#open-items) describes.
use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_core::config::forges::Whose;
use shoal_daemon_base::{
    open_items::{Feed, Sink},
    slow_record,
};
use shoal_forge::items::list::ListRequests as _;
use shoal_protocol::{
    forge::items::{item::Item, link::ItemKind, list::Search},
    time::UnixTime,
};

use super::Manager;

/// How often a followed repository's open items are read again, as linked
/// items are polled.
const POLL: Duration = Duration::from_secs(30);

impl Feed for Manager {
    fn feed(self: Arc<Self>, origin: String, sink: Sink) -> BoxFuture<'static, ()> {
        Box::pin(async move { self.keep_reading_open_items(&origin, &sink).await })
    }
}

impl Manager {
    /// Read the open items of the repository whose origin is `origin` into
    /// `sink`, again after each [`POLL`], until the feed is dropped.
    async fn keep_reading_open_items(&self, origin: &str, sink: &Sink) {
        loop {
            match slow_record::pass("open items", self.read_open_items(origin)).await {
                Ok(items) => sink.read(items, UnixTime::now()),
                Err(error) => sink.failed(format!("{error:#}")),
            }
            tokio::time::sleep(POLL).await;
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
