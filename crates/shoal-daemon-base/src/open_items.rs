//! The open issues and PRs of the repositories someone follows, kept up to
//! date only while someone does, as
//! [open items](../../../docs/design/links.md#open-items) describes.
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

/// What keeps the open items of a repository up to date: a read of its
/// forge, or a follow of what another machine reads.
pub trait Feed: Send + Sync {
    /// Keep `sink` up to date with the open items of the repository whose
    /// origin is `origin`, until the future is dropped.
    fn feed(self: Arc<Self>, origin: String, sink: Sink) -> BoxFuture<'static, ()>;
}

/// The open items of each repository followed now or before, by its
/// origin's key, with who follows them.
#[derive(Default)]
pub struct OpenItemLists {
    lists: Mutex<HashMap<OriginKey, List>>,
}

struct List {
    items: watch::Sender<OpenItems>,
    followers: usize,
    /// The feed, while anyone follows.
    feeding: Option<AbortHandle>,
}

impl OpenItemLists {
    /// Follow the open items of the repository whose origin is `origin`.
    /// The first follower starts `feed`, which runs until the last one
    /// goes; a later follower first sees what the last feed left.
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

    /// Count off a follower of `key`, stopping its feed once none is left.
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

/// A follow of one repository's open items, which ends when dropped.
pub struct Following {
    lists: Arc<OpenItemLists>,
    items: watch::Receiver<OpenItems>,
    key: OriginKey,
}

impl Following {
    /// The open items as last read.
    pub fn current(&self) -> OpenItems {
        self.items.borrow().clone()
    }

    /// Wait until the open items change.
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

/// Where a feed puts what it reads.
#[derive(Clone)]
pub struct Sink(watch::Sender<OpenItems>);

impl Sink {
    /// Record a read at `at` that found `items`.
    pub fn read(&self, items: Vec<Item>, at: UnixTime) {
        self.take(OpenItems::read(items, at));
    }

    /// Record a read that failed with `error`, keeping the items it had.
    pub fn failed(&self, error: String) {
        let failed = self.0.borrow().clone().failed(error);
        self.take(failed);
    }

    /// Take `items` as another machine read them.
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
