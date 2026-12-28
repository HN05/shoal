use anyhow::Result;
use shoal_daemon_base::{log, signals::Wake};
use shoal_forge::updates::Edited;
use shoal_forge_types::{
    items::{item::ItemState, reference::ItemRef},
    updates::{Update, UpdateKind},
};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{State, Write};

use super::cursor::{
    all_pending, cursor_record, item_cursors, pending_updates, save_cursor_record, save_pending,
};
use crate::{daemon::Daemon, follow_ups::FollowUps};

#[derive(Clone)]
pub struct OwnChange<'a> {
    pub url: &'a str,
    pub authored: Vec<String>,
    pub state: Option<ItemState>,
    pub edited: Edited,
}

/// The caller holds the workspace's item claim from before the change, so no
/// poll that observed it can record it first.
pub fn record_own_change(
    db: &Write<'_>,
    workspace_id: &SpaceId,
    change: OwnChange<'_>,
) -> Result<()> {
    let mut record = cursor_record(&db.state(), workspace_id, change.url).unwrap_or_default();
    record.adopt_own_change(change.authored, change.state, &change.edited);
    save_cursor_record(db, workspace_id, change.url, &record)
}

impl crate::Links {
    /// Queue `message`, that a CI job runs again, for the space `id`, which
    /// follows the job by `followed`: its run, its PR or the space's branch.
    pub async fn queue_rerun(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        followed: String,
        message: String,
    ) -> Result<()> {
        (self.queue_shoal_update(daemon, id, (followed, UpdateKind::JobRerun, message))).await
    }

    pub(super) async fn queue_shoal_update(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (url, kind, message): (String, UpdateKind, String),
    ) -> Result<()> {
        let update = Update {
            url,
            kind,
            message,
            delivery: uuid::Uuid::new_v4().to_string(),
            check: None,
            workspace: None,
        };
        let id = id.clone();
        let follow_ups = (self.store)
            .write(move |tx| queue_update(tx, &id, update))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The caller claims the issue's assignees or dependencies. A failure
    /// only lets watches report the change, so it is logged.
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

/// The caller holds the gate a poll checks for such a change from before it.
pub fn record_shoal_change(db: &Write<'_>, url: &str, edited: &Edited) -> Result<()> {
    if edited.is_empty() {
        return Ok(());
    }
    for (id, url) in item_cursors(&db.state(), url) {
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

pub fn queue_update(db: &Write<'_>, workspace_id: &SpaceId, update: Update) -> Result<FollowUps> {
    let mut pending = pending_updates(&db.state(), workspace_id, &update.url);
    let url = update.url.clone();
    pending.push(update);
    save_pending(db, workspace_id, &url, &pending);
    Ok(FollowUps::wake(Wake::ItemUpdates))
}

pub fn acknowledge_deliveries(
    db: &Write<'_>,
    ids: &[SpaceId],
    deliveries: &[String],
) -> Result<FollowUps> {
    for (id, url, mut pending) in all_pending(&db.state(), ids) {
        let count = pending.len();
        pending.retain(|update| !deliveries.contains(&update.delivery));
        if pending.len() != count {
            save_pending(db, &id, &url, &pending);
        }
    }
    Ok(FollowUps::wake(Wake::Agents))
}

pub fn pending_on_cursor(state: &State, id: &SpaceId, urls: &[String]) -> Vec<Update> {
    (all_pending(state, std::slice::from_ref(id)).into_iter())
        .filter(|(_, url, _)| urls.contains(url))
        .flat_map(|(_, _, pending)| pending)
        .collect()
}

#[cfg(test)]
mod tests;
