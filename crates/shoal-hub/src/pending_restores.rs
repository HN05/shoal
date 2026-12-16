use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::{Deferred, Reservations};
use shoal_store::{Key, State};

use crate::{Hub, notices::reservations};

shoal_store::stored_record! {
    pub(crate) PendingRestoreKind(PendingRestore) kind hub_pending_restores {
        fn key(row: &PendingRestore) -> Key {
            Key::new(row.space_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = PendingRestoreWriter;
    samples = vec![PendingRestore { space_id: SpaceId::from("work".to_owned()) }];
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct PendingRestore {
    space_id: SpaceId,
}

pub(crate) fn pending(state: &State, id: &SpaceId) -> bool {
    state
        .get::<PendingRestoreKind>(&Key::new(id.as_str()))
        .is_some()
}

pub(crate) fn ids(state: &State) -> Vec<SpaceId> {
    state
        .all::<PendingRestoreKind>()
        .map(|row| row.space_id.clone())
        .collect()
}

impl Hub {
    pub(crate) async fn defer_restore_claim(&self, space_id: SpaceId) -> Result<()> {
        self.store
            .write(move |tx| {
                tx.put(&PendingRestoreWriter::new(), PendingRestore { space_id });
                Ok(())
            })
            .await
    }

    pub(crate) async fn acknowledge_restores(
        &self,
        restored: Vec<SpaceId>,
        notice_floor: u64,
        assigned: Reservations,
    ) -> Result<()> {
        if restored.is_empty() && assigned.is_empty() {
            return Ok(());
        }
        self.store
            .write(move |tx| {
                crate::notices::observe(tx, notice_floor);
                let pending = reservations::pending(&tx.state());
                for (space, orders) in confirmed(pending, &restored, assigned) {
                    if restored.contains(&space) {
                        tx.remove(&PendingRestoreWriter::new(), &Key::new(space.as_str()));
                    }
                    reservations::confirm(tx, &space, &orders)?;
                }
                Ok(())
            })
            .await?;
        self.wake_outbox();
        Ok(())
    }
}

fn confirmed(deferred: Deferred, restored: &[SpaceId], mut assigned: Reservations) -> Reservations {
    assigned.retain(|space, orders| {
        let Some(expected) = deferred.get(space) else {
            return false;
        };
        let complete = expected.len() == orders.len();
        (complete || !restored.contains(space))
            && expected
                .iter()
                .take(orders.len())
                .eq(orders.iter().map(|(id, _)| id))
    });
    for space in restored {
        if !deferred.contains_key(space) {
            assigned.insert(space.clone(), Vec::new());
        }
    }
    assigned
}

#[cfg(test)]
mod tests;
