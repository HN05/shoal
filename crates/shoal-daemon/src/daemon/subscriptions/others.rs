//! The records a subscription sends beside the view's: the entries of a
//! space's log, which is history, the open items of repositories, which
//! their forges give, and the copies of the user's alerts that other
//! machines keep, which the hub gives. It reads them again after each
//! change and sends what differs.
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_protocol::log::LogTopic;
use shoal_protocol::subscriptions::records::{Record, RecordKey};
use shoal_store::watches::Watch;
use tokio::sync::watch;

use super::open_items::OpenItemFollows;
use super::sight::Sight;
use crate::daemon::{Manager, scope::Caller, view::Current};
use crate::model::Space;
use crate::protocol::Body;

/// Records by key, each with its JSON, which tells a changed one apart.
pub(super) type Records = BTreeMap<RecordKey, (Record, serde_json::Value)>;

/// The log, the open items and the copies of the user's alerts a
/// subscription follows.
pub(super) struct Others {
    log: Option<LogTopic>,
    keeper: Option<shoal_protocol::hub::Machine>,
    follows: OpenItemFollows,
    /// Changed as other machines' copies of the user's alerts do.
    copies: Option<watch::Receiver<u64>>,
    /// Changed with what the agent queue's listing reads, which may change
    /// what Shoal does about an open item, such as a queued launch's
    /// blockers, without changing a record of the view.
    listing: Option<Watch>,
}

impl Others {
    pub fn new(
        log: Option<LogTopic>,
        keeper: Option<shoal_protocol::hub::Machine>,
        follows: OpenItemFollows,
        copies: Option<watch::Receiver<u64>>,
        listing: Option<Watch>,
    ) -> Self {
        Self {
            log,
            keeper,
            follows,
            copies,
            listing,
        }
    }

    pub fn follows_log(&self) -> bool {
        self.log.is_some()
    }

    pub fn follows_items(&self) -> bool {
        !self.follows.is_empty()
    }

    /// Wait until the open items, what Shoal does about them or the copies
    /// of the user's alerts may have changed; never without either.
    pub async fn changed(&mut self) -> Result<()> {
        tokio::select! {
            changed = self.follows.changed() => changed,
            changed = watched(&mut self.copies) => changed,
            () = listed(&mut self.listing) => Ok(()),
        }
    }

    /// The log's entries and the open items as `caller`, who sees `sight`
    /// of `current`, may read them now.
    pub async fn records(
        &self,
        manager: &Manager,
        caller: &Caller,
        current: &Current,
        sight: &Sight,
    ) -> Result<Records> {
        let mut found = Vec::new();
        if !self.follows.is_empty() {
            let spaces = seen_spaces(current, sight);
            found.extend(self.follows.records(manager, caller, &spaces).await?);
        }
        if sight.users_alerts() {
            let elsewhere = manager.notifications.copies().into_iter();
            found.extend(elsewhere.map(Record::Alert));
        }
        if let Some(log) = &self.log {
            let entries = manager
                .log(log.space.as_ref(), log.filter, log.limit)
                .await?;
            found.extend(entries.into_iter().map(|mut entry| {
                if let Some(machine) = &self.keeper {
                    entry.files_kept_on(&machine.name);
                }
                Record::LogEntry(Box::new(entry))
            }));
        }
        let mut records = Records::new();
        for record in found {
            let value = serde_json::to_value(&record)?;
            records.insert(record.key(), (record, value));
        }
        Ok(records)
    }
}

/// The next change `watch` sees; never without one.
async fn watched<T>(watch: &mut Option<watch::Receiver<T>>) -> Result<()> {
    match watch {
        Some(watch) => Ok(watch.changed().await?),
        None => std::future::pending().await,
    }
}

/// The next change of the agent queue's listing, which it takes; never
/// without a watch of it.
async fn listed(listing: &mut Option<Watch>) {
    match listing {
        Some(listing) => drop(listing.changed().await),
        None => std::future::pending().await,
    }
}

/// The spaces of `current` that `sight` reads.
fn seen_spaces(current: &Current, sight: &Sight) -> Vec<Space> {
    let spaces = (current.records.members()).filter_map(|member| match &member.record {
        Record::Space(record) => Some(&record.space),
        _ => None,
    });
    let read = sight.read_spaces();
    let seen = spaces.filter(|space| read.is_none_or(|read| read.contains(&space.id)));
    seen.cloned().collect()
}

/// What changed from `before` to `after`: each new or changed record, then
/// each removed one.
pub(super) fn changes(before: &Records, after: &Records) -> Vec<Body> {
    let changed = after
        .iter()
        .filter(|(key, (_, value))| before.get(*key).is_none_or(|(_, sent)| sent != value))
        .map(|(_, (record, _))| Body::RecordChanged(record.clone()));
    let removed = before
        .keys()
        .filter(|key| !after.contains_key(*key))
        .map(|key| Body::RecordRemoved(key.clone()));
    changed.chain(removed).collect()
}
