//! What a space's watch cursors record besides what they saw: changes they
//! need not report and updates they hold.
use anyhow::Result;
use shoal_daemon_base::{log, signals::Wake};
use shoal_forge::updates::Edited;
use shoal_forge_types::{
    items::{item::ItemState, reference::ItemRef},
    updates::Update,
};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::cursor::{
    all_pending, cursor_record, item_cursors, pending_updates, save_cursor_record, save_pending,
};
use crate::follow_ups::FollowUps;

/// A change the workspace's agent made to `url` through Shoal, which its
/// watches do not report back: the comments, replies or reviews it posted,
/// the state it set and the details it edited.
#[derive(Clone)]
pub struct OwnChange<'a> {
    pub url: &'a str,
    pub authored: Vec<String>,
    pub state: Option<ItemState>,
    pub edited: Edited,
}

/// Record `change` on the workspace's cursor. The caller holds the workspace's
/// item claim from before the change, so no poll that observed it can record it
/// first.
pub fn record_own_change(
    db: &Write<'_>,
    workspace_id: &SpaceId,
    change: OwnChange<'_>,
) -> Result<()> {
    let mut record = cursor_record(db, workspace_id, change.url)?.unwrap_or_default();
    record.adopt_own_change(change.authored, change.state, &change.edited);
    save_cursor_record(db, workspace_id, change.url, &record)
}

impl crate::Links {
    /// Record `edited`, the change Shoal just made on its own to the
    /// assignees or dependencies of the issue `url`, as every space's own
    /// change, so no watch reports it. The caller claims the issue's
    /// assignees or dependencies. A failure only lets watches report it,
    /// so it is logged.
    pub async fn record_shoal_edit(&self, url: &ItemRef, edited: Edited) {
        if edited.is_empty() {
            return;
        }
        let issue = url.clone();
        let recorded = (self.store)
            .write(move |tx| record_shoal_change(tx, issue.url(), &edited))
            .await;
        if let Err(error) = recorded {
            log!("Shoal's change of {url} not recorded: {error:#}");
        }
    }
}

/// Record `edited`, a change Shoal made to the item at `url` on its own,
/// such as an assignee it added, on every space's cursor of the item, so
/// no watch reports it. The caller holds the gate a poll checks for such a
/// change from before it.
pub fn record_shoal_change(db: &Write<'_>, url: &str, edited: &Edited) -> Result<()> {
    if edited.is_empty() {
        return Ok(());
    }
    for (id, url) in item_cursors(db, url)? {
        let change = OwnChange {
            url: &url,
            authored: Vec::new(),
            state: None,
            edited: edited.clone(),
        };
        record_own_change(db, &id, change)?;
    }
    Ok(())
}

/// Queue an update for the workspace's next watch of `update.url`, ahead of
/// newly observed activity, waking the watches that wait for it.
pub fn queue_update(db: &Write<'_>, workspace_id: &SpaceId, update: Update) -> Result<FollowUps> {
    let mut pending = pending_updates(db, workspace_id, &update.url)?;
    let url = update.url.clone();
    pending.push(update);
    save_pending(db, workspace_id, &url, &pending)?;
    Ok(FollowUps::wake(Wake::ItemUpdates))
}

/// Remove `deliveries` from the pending updates of the workspaces `ids`;
/// updates queued after them stay pending. The waits for an idle agent's
/// updates read them again.
pub fn acknowledge_deliveries(
    db: &Write<'_>,
    ids: &[SpaceId],
    deliveries: &[String],
) -> Result<FollowUps> {
    for (id, url, mut pending) in all_pending(db, ids)? {
        let count = pending.len();
        pending.retain(|update| !deliveries.contains(&update.delivery));
        if pending.len() != count {
            save_pending(db, &id, &url, &pending)?;
        }
    }
    Ok(FollowUps::wake(Wake::Agents))
}

/// The updates pending on the cursor of the space `id` for the items at
/// `urls`.
pub fn pending_on_cursor(
    db: &rusqlite::Connection,
    id: &SpaceId,
    urls: &[String],
) -> Result<Vec<Update>> {
    Ok(all_pending(db, std::slice::from_ref(id))?
        .into_iter()
        .filter(|(_, url, _)| urls.contains(url))
        .flat_map(|(_, _, pending)| pending)
        .collect())
}

#[cfg(test)]
mod tests;
