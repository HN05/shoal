//! The deliveries from other machines that alerts here stand for, so a
//! machine that sends one again queues it once.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::delivery_ids::DeliveryId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::record::{KeptKind, alert_key};
use shoal_protocol::subscriptions::changes::Affected;

shoal_store::stored_record! {
    /// A delivery, by its ID, which goes with the alert that stands for it.
    pub(crate) DeliveryKind(Delivered) kind alert_deliveries {
        const REFERENCES: &'static [Reference<Delivered>] = &[Reference::kind::<KeptKind>(
            "alert",
            |delivered| Some(alert_key(delivered.alert_id)),
            OnRemove::Refuse,
        )];

        const INDEXES: &'static [Index<Delivered>] = &[BY_ALERT];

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

const BY_ALERT: Index<Delivered> = Index {
    name: "by_alert",
    key: |delivered| Some(alert_key(delivered.alert_id)),
};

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

pub(super) fn remove_all(tx: &Write<'_>, id: i64) {
    let state = tx.state();
    for delivered in state.find::<DeliveryKind>(&BY_ALERT, &alert_key(id)) {
        tx.remove(
            &DeliveryWriter::new(),
            &Key::new(delivered.delivery.as_str()),
        );
    }
}

/// Have the deliveries the alert `from` stands for stand for the alert
/// `to`, which takes its place.
pub(super) fn renumber(tx: &Write<'_>, from: i64, to: i64) {
    let state = tx.state();
    let standing = state.find::<DeliveryKind>(&BY_ALERT, &alert_key(from));
    for delivered in standing {
        record(tx, &delivered.delivery, to);
    }
}

#[cfg(test)]
mod tests;
