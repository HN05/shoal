use anyhow::Result;
use shoal_daemon_base::{alerts::MAX_UNREAD_BYTES, log};
use shoal_forge_types::updates::Update;
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::model::SpaceRef;

use super::changes::acknowledge_deliveries;
use crate::{Links, daemon::Daemon};

/// A share of what a coordinator's unread messages may take, so that it fits
/// beside others.
pub const EVENT_LIMIT: usize = MAX_UNREAD_BYTES / 6;

impl Links {
    pub async fn pass_up_delegated_activity(&self, daemon: &dyn Daemon) -> Result<()> {
        if !daemon.hub().reaches_hub() {
            return Ok(());
        }
        let agents = daemon.agents().own_agents().await?;
        let records = self.records.clone();
        let groups = (self.store)
            .read(move |db| records.tree().delegated_elsewhere(db, &agents))
            .await?;
        for (above, spaces) in groups {
            self.pass_up_group(daemon, &above, &spaces).await;
        }
        Ok(())
    }

    async fn pass_up_group(&self, daemon: &dyn Daemon, above: &SpaceId, spaces: &[SpaceRef]) {
        let mut coordinated = Coordinated {
            below: &spaces[0].id,
            known: None,
        };
        for space in spaces {
            let passed = (self.pass_up_space(daemon, above, space, &mut coordinated)).await;
            if let Err(error) = passed {
                log!("activity of {} for its coordinator: {error:#}", space.name);
            }
        }
    }

    /// A space with none queued, as most are at each sweep, is read without
    /// the claim.
    async fn pass_up_space(
        &self,
        daemon: &dyn Daemon,
        above: &SpaceId,
        space: &SpaceRef,
        coordinated: &mut Coordinated<'_>,
    ) -> Result<()> {
        let queued = self.delegated_pending(std::slice::from_ref(space), None);
        if queued.await?.is_empty() {
            return Ok(());
        }
        let Some(_claim) = self.claims.try_space_items([&space.id]).await? else {
            return Ok(());
        };
        let updates = self.activity_to_pass_up(space).await?;
        if updates.is_empty() || !coordinated.has_agent(daemon).await {
            return Ok(());
        }
        self.pass_up_activity(daemon, above, space, updates).await
    }

    /// The caller holds the space's item claim.
    async fn activity_to_pass_up(&self, space: &SpaceRef) -> Result<Vec<Update>> {
        let batch = (self.delegated_pending(std::slice::from_ref(space), None)).await?;
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        self.fit_within(batch, EVENT_LIMIT).await
    }

    /// The activity leaves the cursors only once the hub took it, so a sweep
    /// resends what a lost link or a refusal left.
    async fn pass_up_activity(
        &self,
        daemon: &dyn Daemon,
        above: &SpaceId,
        space: &SpaceRef,
        updates: Vec<Update>,
    ) -> Result<()> {
        let deliveries = updates.iter().map(|update| update.delivery.clone());
        let deliveries = deliveries.collect::<Vec<_>>();
        let delivery = activity_delivery(&space.id, &deliveries);
        let message = activity_message(updates);
        (daemon
            .relay()
            .pass_up_activity(above.clone(), space, message, delivery))
        .await?;
        let id = space.id.clone();
        let follow_ups = (self.store)
            .write(move |tx| acknowledge_deliveries(tx, &[id], &deliveries))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }
}

struct Coordinated<'a> {
    below: &'a SpaceId,
    known: Option<bool>,
}

impl Coordinated<'_> {
    async fn has_agent(&mut self, daemon: &dyn Daemon) -> bool {
        match self.known {
            Some(known) => known,
            None => *(self.known).insert(daemon.hub().coordinator_elsewhere(self.below).await),
        }
    }
}

fn activity_message(updates: Vec<Update>) -> String {
    let lines = updates.into_iter().map(|mut update| {
        update.workspace = None;
        update.to_string()
    });
    shoal_text::cut_bytes(lines.collect::<Vec<_>>().join("\n"), EVENT_LIMIT)
}

/// The same for each sweep that resends those updates, as after a reply that
/// was lost.
fn activity_delivery(space: &SpaceId, deliveries: &[String]) -> DeliveryId {
    let mut deliveries = deliveries.to_vec();
    deliveries.sort();
    deliveries.dedup();
    DeliveryId::from(format!("item activity {space}: {}", deliveries.join(" ")))
}

#[cfg(test)]
mod tests;
