use anyhow::Result;
use shoal_store::Write;

use shoal_forge_types::updates::Update;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::Alert, links::Updates, protocol::MAX_FRAME};

use super::cursor::{all_pending, save_pending};
use crate::Links;

pub const RESPONSE_LIMIT: usize = MAX_FRAME - 256;

impl Links {
    /// Updates sharing a delivery are acknowledged together, so a delivery
    /// is cut only when it comes first and does not fit alone; its remainder
    /// then moves to a new delivery and stays pending once the sent part is
    /// acknowledged. The caller holds the item claims of the workspaces in
    /// `batch`.
    pub async fn fit_response(&self, batch: Batch, reserved: usize) -> Result<Vec<Update>> {
        (self.fit_within(batch, RESPONSE_LIMIT.saturating_sub(reserved))).await
    }

    pub async fn fit_within(&self, mut batch: Batch, limit: usize) -> Result<Vec<Update>> {
        match frame_cut(&batch, limit) {
            Cut::Between(fitting) => batch.truncate(fitting),
            Cut::Inside(fitting) => {
                let (workspace, update) = &batch[0];
                let (workspace, delivery) = (workspace.clone(), update.delivery.clone());
                self.store
                    .write(move |tx| redeliver_after(tx, &workspace, &delivery, fitting))
                    .await?;
                batch.truncate(fitting);
            }
        }
        Ok(batch.into_iter().map(|(_, update)| update).collect())
    }
}

pub type Batch = Vec<(SpaceId, Update)>;

pub fn own_batch(id: &SpaceId, updates: Vec<Update>) -> Batch {
    updates
        .into_iter()
        .map(|update| (id.to_owned(), update))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cut {
    Between(usize),
    Inside(usize),
}

pub fn frame_cut(batch: &Batch, limit: usize) -> Cut {
    let sizes = batch
        .iter()
        .map(|(_, update)| serde_json::to_vec(update).map_or(usize::MAX, |bytes| bytes.len()) + 1)
        .collect::<Vec<_>>();
    let mut size = 0_usize;
    let mut fitting = 0;
    while fitting < batch.len() {
        let delivery = &batch[fitting].1.delivery;
        let end = fitting
            + batch[fitting..]
                .iter()
                .take_while(|(_, update)| update.delivery == *delivery)
                .count();
        let group = sizes[fitting..end]
            .iter()
            .fold(0_usize, |size, bytes| size.saturating_add(*bytes));
        if size.saturating_add(group) >= limit {
            if fitting > 0 {
                break;
            }
            let mut size = 0_usize;
            let inside = sizes[..end]
                .iter()
                .take_while(|bytes| {
                    size = size.saturating_add(**bytes);
                    size < limit
                })
                .count();
            return if inside < end {
                Cut::Inside(inside.max(1))
            } else {
                Cut::Between(end)
            };
        }
        size += group;
        fitting = end;
    }
    Cut::Between(fitting)
}

fn redeliver_after(db: &Write<'_>, workspace: &SpaceId, delivery: &str, kept: usize) -> Result<()> {
    let next = uuid::Uuid::new_v4().to_string();
    let mut seen = 0;
    for (id, url, mut pending) in all_pending(&db.state(), std::slice::from_ref(workspace)) {
        let mut moved = false;
        for update in &mut pending {
            if update.delivery == delivery {
                seen += 1;
                if seen > kept {
                    update.delivery.clone_from(&next);
                    moved = true;
                }
            }
        }
        if moved {
            save_pending(db, &id, &url, &pending);
        }
    }
    Ok(())
}

pub fn with_unread_messages(mut updates: Updates, messages: Vec<Alert>) -> Result<Updates> {
    if updates.updates.is_empty() || messages.is_empty() {
        return Ok(updates);
    }
    let size = serde_json::to_vec(&updates)?.len() + serde_json::to_vec(&messages)?.len();
    if size <= RESPONSE_LIMIT {
        updates.alerts = messages;
    }
    Ok(updates)
}

#[cfg(test)]
mod tests;
