use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::delivery_ids::DeliveryId;
use shoal_store::{Key, State, Write};

use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) WithdrawnCopyKind(WithdrawnCopy) kind withdrawn_alert_copies {
        fn key(withdrawn: &WithdrawnCopy) -> Key {
            Key::new(withdrawn.delivery.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = WithdrawnCopyWriter;
    samples = tests::withdrawn_copies();
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct WithdrawnCopy {
    delivery: DeliveryId,
    withdrawn_at: UnixTime,
}

/// Longer than the hub holds a copy for a machine that is offline.
const COPY_ARRIVES_WITHIN: Duration = Duration::from_secs(14 * 24 * 60 * 60);

pub(super) fn is_withdrawn(state: &State, delivery: &DeliveryId) -> bool {
    (state.get::<WithdrawnCopyKind>(&Key::new(delivery.as_str()))).is_some()
}

pub(super) fn record(tx: &Write<'_>, delivery: DeliveryId, now: UnixTime) {
    let writer = WithdrawnCopyWriter::new();
    let state = tx.state();
    let past = (state.all::<WithdrawnCopyKind>())
        .filter(|withdrawn| withdrawn.withdrawn_at < now - COPY_ARRIVES_WITHIN);
    for withdrawn in past {
        tx.remove(&writer, &Key::new(withdrawn.delivery.as_str()));
    }
    tx.put(
        &writer,
        WithdrawnCopy {
            delivery,
            withdrawn_at: now,
        },
    );
}

#[cfg(test)]
mod tests;
