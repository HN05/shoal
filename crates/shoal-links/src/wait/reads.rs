//! The reads of item activity that watches and polls make with the user's
//! own logins, which they share with the hub's other machines, and the
//! alert when a forge limits them.
use anyhow::Result;
use futures_util::{StreamExt, TryStreamExt, stream};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_forge::{
    activity::ActivityRequests, transport::account::Account, transport::limits::rate_limited,
    updates::Snapshot,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{link::Selection, reference::ItemRef},
};
use shoal_protocol::alerts::AlertKind;
use tokio::time::Instant;

use crate::Links;

/// Who reads an item: whether a space links it, so a failure leaves an
/// unread snapshot, and whether the read is shared with the machines that
/// follow it.
#[derive(Clone, Copy)]
struct Reader {
    linked: bool,
    shared: bool,
}

/// How many of one space's items a poll reads at once, each with several
/// requests, which bounds the requests a poll has in flight.
const ITEMS_READ_AT_ONCE: usize = 4;

/// An item a poll reads, with the activity its space already recorded of
/// it, which spares the read what that holds.
pub struct Lookup {
    pub item: ItemRef,
    pub known: Option<Snapshot>,
}

impl From<ItemRef> for Lookup {
    fn from(item: ItemRef) -> Self {
        Self { item, known: None }
    }
}

impl Links {
    /// The activity of `items`, each read from the forge its URL names, so
    /// a worktree Git cannot read holds none of it back.
    pub async fn item_activity(
        &self,
        items: Vec<Lookup>,
        selection: &Selection,
    ) -> Result<Vec<(String, Snapshot)>> {
        let reader = Reader {
            linked: selection.input.is_none(),
            shared: false,
        };
        self.read_items(items, reader).await
    }

    /// The activity of the linked `items` a background poll reads, which it
    /// shares with the machines that follow them. A watch's reads stay its
    /// own: a background poll of its space could otherwise take one before
    /// the watch records it.
    pub async fn polled_item_activity(
        &self,
        items: Vec<Lookup>,
    ) -> Result<Vec<(String, Snapshot)>> {
        let reader = Reader {
            linked: true,
            shared: true,
        };
        self.read_items(items, reader).await
    }

    async fn read_items(
        &self,
        items: Vec<Lookup>,
        reader: Reader,
    ) -> Result<Vec<(String, Snapshot)>> {
        let account = &self.forges.user_account();
        stream::iter(items)
            .map(|lookup| async move {
                let snapshot = self.read_item_activity(account, &lookup, reader).await?;
                Ok((lookup.item.to_string(), snapshot))
            })
            .buffered(ITEMS_READ_AT_ONCE)
            .try_collect()
            .await
    }

    /// The activity of each of `items` the forge reads in full, leaving out
    /// the others.
    pub async fn complete_reads(&self, items: Vec<ItemRef>) -> Vec<(String, Snapshot)> {
        let account = &self.forges.user_account();
        stream::iter(items.into_iter().map(Lookup::from))
            .map(|lookup| async move {
                let reader = Reader {
                    linked: false,
                    shared: false,
                };
                let read = self
                    .read_item_activity(account, &lookup, reader)
                    .await
                    .ok()?;
                let complete = read.errors().next().is_none();
                complete.then(|| (lookup.item.to_string(), read))
            })
            .buffered(ITEMS_READ_AT_ONCE)
            .filter_map(std::future::ready)
            .collect()
            .await
    }

    /// The activity of `lookup`'s item. The forge failing to read a linked
    /// item leaves an unread snapshot, so a watch reports the failure as it
    /// reports one of the item's sources; an item named on the command line
    /// still fails, so a mistyped number does not wait silently. A shared
    /// read tells the machines that follow the item of each failure, even
    /// one to find its forge, which fails this machine's read.
    async fn read_item_activity(
        &self,
        account: &Account,
        lookup: &Lookup,
        reader: Reader,
    ) -> Result<Snapshot> {
        let item = &lookup.item;
        let linked = reader.linked;
        let began = Instant::now();
        let forge = self.linked_forge(item, reader, began).await?;
        let read = match forge
            .item_activity(account, item, lookup.known.as_ref())
            .await
        {
            Err(error) if linked && rate_limited(&error).is_none() => {
                Ok(Snapshot::unread_item(item.kind(), &error))
            }
            read => read,
        };
        // A rate limit withdraws this machine as the forge's poller instead.
        if let Ok(snapshot) = &read
            && reader.shared
        {
            self.share_read(item, snapshot, began);
        }
        read
    }

    /// The forge of `item`. A `reader` that shares its read shares a
    /// failure to find it with the item's followers, as the failure of the
    /// read that began at `began`.
    async fn linked_forge(
        &self,
        item: &ItemRef,
        reader: Reader,
        began: Instant,
    ) -> Result<ForgeRepo> {
        let forge = self.forges.item_forge(item).await;
        if let Err(error) = &forge
            && reader.shared
            && rate_limited(error).is_none()
        {
            self.share_read(item, &Snapshot::unread_item(item.kind(), error), began);
        }
        forge
    }

    /// Tell the user when `error` is a forge's rate limit, and whether it is.
    pub async fn notify_rate_limit(&self, error: &anyhow::Error) -> bool {
        let Some(limit) = rate_limited(error) else {
            return false;
        };
        let message = format!(
            "{} is limiting Shoal's requests until {}; polling waits until then",
            limit.host,
            limit.until.local_minutes()
        );
        let alert = NewAlert::shoal(AlertKind::ForgeLimited, About::default(), message);
        self.notifications.notify_user(alert).await;
        true
    }
}

#[cfg(test)]
mod tests;
