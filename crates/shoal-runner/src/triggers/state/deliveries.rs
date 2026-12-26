use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::triggers::WebhookRequest;
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A webhook request a trigger accepted, kept from before its `202` until
    /// the transaction that records its firing's run, so it fires once
    /// whatever restarts come between.
    pub(crate) DeliveryKind(Delivery) kind trigger_deliveries {
        const INDEXES: &'static [Index<Delivery>] = &[BY_SCOPE];

        fn key(delivery: &Delivery) -> Key {
            delivery_key(delivery.id)
        }
    }
    schema = crate::SCHEMA;
    writer = DeliveryWriter;
    samples = tests::deliveries();
}

const BY_SCOPE: Index<Delivery> = Index {
    name: "by_scope",
    key: |delivery| Some(Key::new(delivery.scope.as_str())),
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Delivery {
    pub id: i64,
    pub scope: String,
    pub name: String,
    pub at: UnixTime,
    pub request: WebhookRequest,
}

fn delivery_key(id: i64) -> Key {
    Key::new(id.to_string())
}

pub fn keep(
    tx: &Write<'_>,
    (scope, name): (&str, &str),
    at: UnixTime,
    request: WebhookRequest,
) -> i64 {
    let writer = DeliveryWriter::new();
    let id = shoal_store::kind_ids::next(tx, &writer);
    let delivery = Delivery {
        id,
        scope: scope.to_owned(),
        name: name.to_owned(),
        at,
        request,
    };
    tx.put(&writer, delivery);
    id
}

pub fn get(state: &State, id: i64) -> Option<Delivery> {
    state.get::<DeliveryKind>(&delivery_key(id)).cloned()
}

/// Oldest first, as they arrived.
pub fn all(state: &State) -> Vec<Delivery> {
    let mut deliveries: Vec<Delivery> = state.all::<DeliveryKind>().cloned().collect();
    deliveries.sort_by_key(|delivery| delivery.id);
    deliveries
}

pub fn forget(tx: &Write<'_>, id: i64) {
    tx.remove(&DeliveryWriter::new(), &delivery_key(id));
}

pub(crate) fn forget_scope(tx: &Write<'_>, scope: &str) {
    let state = tx.state();
    for delivery in state.find::<DeliveryKind>(&BY_SCOPE, &Key::new(scope)) {
        forget(tx, delivery.id);
    }
}

#[cfg(test)]
mod tests;
