use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::{
    forge::items::item::Item, open_items::OpenItems, repository::OriginKey, time::UnixTime,
};
use tokio::{sync::watch, task::AbortHandle};

pub trait Feed: Send + Sync {
    fn feed(self: Arc<Self>, origin: String, sink: Sink) -> BoxFuture<'static, ()>;
}

#[derive(Default)]
pub struct OpenItemLists {
    lists: Mutex<HashMap<OriginKey, List>>,
}

struct List {
    items: watch::Sender<OpenItems>,
    followers: usize,
    feeding: Option<AbortHandle>,
}

impl OpenItemLists {
    pub fn follow(self: &Arc<Self>, origin: &str, feed: Arc<dyn Feed>) -> Following {
        let key = OriginKey::of(origin);
        let mut lists = self.lists.lock().unwrap();
        let list = lists.entry(key.clone()).or_insert_with(|| List {
            items: watch::Sender::new(OpenItems::default()),
            followers: 0,
            feeding: None,
        });
        list.followers += 1;
        if list.feeding.is_none() {
            let sink = Sink(list.items.clone());
            let fed = tokio::spawn(feed.feed(origin.to_owned(), sink));
            list.feeding = Some(fed.abort_handle());
        }
        Following {
            lists: self.clone(),
            items: list.items.subscribe(),
            key,
        }
    }

    fn unfollow(&self, key: &OriginKey) {
        let mut lists = self.lists.lock().unwrap();
        let Some(list) = lists.get_mut(key) else {
            return;
        };
        list.followers -= 1;
        if list.followers == 0
            && let Some(feeding) = list.feeding.take()
        {
            feeding.abort();
        }
    }
}

pub struct Following {
    lists: Arc<OpenItemLists>,
    items: watch::Receiver<OpenItems>,
    key: OriginKey,
}

impl Following {
    pub fn current(&self) -> OpenItems {
        self.items.borrow().clone()
    }

    pub async fn changed(&mut self) -> Result<()> {
        self.items.changed().await?;
        Ok(())
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        self.lists.unfollow(&self.key);
    }
}

#[derive(Clone)]
pub struct Sink(watch::Sender<OpenItems>);

impl Sink {
    pub fn read(&self, items: Vec<Item>, at: UnixTime) {
        self.take(OpenItems::read(items, at));
    }

    pub fn failed(&self, error: String) {
        let failed = self.0.borrow().clone().failed(error);
        self.take(failed);
    }

    pub fn take(&self, items: OpenItems) {
        self.0.send_if_modified(|current| {
            let changed = *current != items;
            *current = items;
            changed
        });
    }
}

#[cfg(test)]
mod tests;
