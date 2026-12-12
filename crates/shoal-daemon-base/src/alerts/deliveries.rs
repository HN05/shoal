//! The deliveries from other machines that alerts here stand for, so a
//! machine that sends one again queues it once.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::delivery_ids::DeliveryId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::record::{KeptKind, alert_key};
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// A delivery, by its ID, which goes with the alert that stands for it.
    pub(crate) DeliveryKind(Delivered) kind alert_deliveries {
        const REFERENCES: &'static [Reference<Delivered>] = &[Reference::kind::<KeptKind>(
            "alert",
            |delivered| Some(alert_key(delivered.alert_id)),
            OnRemove::Cascade,
        )];

        fn key(delivered: &Delivered) -> Key {
            Key::new(delivered.delivery.as_str())
        }

        fn affects(_state: &State, delivered: &Delivered) -> Vec<Affected> {
            vec![Affected::Alert(delivered.alert_id)]
        }
    }
    schema = crate::SCHEMA;
    writer = DeliveryWriter;
    samples = tests::deliveries();
}

/// A delivery and the alert that stands for it.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Delivered {
    delivery: DeliveryId,
    alert_id: i64,
}

/// The alert that stands for `delivery`.
pub(super) fn alert_of(state: &State, delivery: &DeliveryId) -> Option<i64> {
    let delivered = state.get::<DeliveryKind>(&Key::new(delivery.as_str()))?;
    Some(delivered.alert_id)
}

/// Record that the alert `id` stands for `delivery`.
pub(super) fn record(tx: &Write<'_>, delivery: &DeliveryId, id: i64) {
    let delivered = Delivered {
        delivery: delivery.clone(),
        alert_id: id,
    };
    tx.put(&DeliveryWriter::new(), delivered);
}

/// Have the deliveries the alert `from` stands for stand for the alert
/// `to`, which takes its place.
pub(super) fn renumber(tx: &Write<'_>, from: i64, to: i64) {
    let state = tx.state();
    let standing = (state.all::<DeliveryKind>()).filter(|delivered| delivered.alert_id == from);
    for delivered in standing {
        record(tx, &delivered.delivery, to);
    }
}

#[cfg(test)]
mod tests;
