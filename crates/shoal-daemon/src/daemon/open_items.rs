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

const POLL_INTERVAL: Duration = Duration::from_secs(30);

const HUB_RETRY_DELAY: Duration = Duration::from_secs(5);

impl Feed for Manager {
    fn feed(self: Arc<Self>, origin: String, sink: Sink) -> BoxFuture<'static, ()> {
        Box::pin(async move { self.keep_reading_open_items(&origin, &sink).await })
    }
}

impl Manager {
    async fn keep_reading_open_items(&self, origin: &str, sink: &Sink) {
        loop {
            match self.hub.reads_open_items_through_hub(self).await {
                Ok(true) => {
                    let followed = self.hub.follow_open_items(origin, sink).await;
                    if let Err(error) = followed {
                        sink.failed(format!("could not follow the hub's read: {error:#}"));
                    }
                    tokio::time::sleep(HUB_RETRY_DELAY).await;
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
                    tokio::time::sleep(POLL_INTERVAL).await;
                }
                Err(error) => {
                    sink.failed(format!("{error:#}"));
                    tokio::time::sleep(POLL_INTERVAL).await;
                }
            }
        }
    }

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
