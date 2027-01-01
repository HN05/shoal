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

pub(super) type Records = BTreeMap<RecordKey, (Record, serde_json::Value)>;

pub(super) struct Others {
    log: Option<LogTopic>,
    keeper: Option<shoal_protocol::hub::Machine>,
    follows: OpenItemFollows,
    copies: Option<watch::Receiver<u64>>,
    /// What the agent queue's listing reads may change what Shoal does about an
    /// open item without changing a record of the view.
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

    pub async fn changed(&mut self) -> Result<()> {
        tokio::select! {
            changed = self.follows.changed() => changed,
            changed = watched(&mut self.copies) => changed,
            () = listed(&mut self.listing) => Ok(()),
        }
    }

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

async fn watched<T>(watch: &mut Option<watch::Receiver<T>>) -> Result<()> {
    match watch {
        Some(watch) => Ok(watch.changed().await?),
        None => std::future::pending().await,
    }
}

async fn listed(listing: &mut Option<Watch>) {
    match listing {
        Some(listing) => drop(listing.changed().await),
        None => std::future::pending().await,
    }
}

fn seen_spaces(current: &Current, sight: &Sight) -> Vec<Space> {
    let spaces = (current.records.members()).filter_map(|member| match &member.record {
        Record::Space(record) => Some(&record.space),
        _ => None,
    });
    let read = sight.read_spaces();
    let seen = spaces.filter(|space| read.is_none_or(|read| read.contains(&space.id)));
    seen.cloned().collect()
}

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
