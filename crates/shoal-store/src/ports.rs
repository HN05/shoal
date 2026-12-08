//! The record core's ports table keeps of a port's reason. No code reads it
//! since the ports moved into the leases' records: core keeps the table,
//! which the leases' migration reads, until the floor passes that migration.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

crate::stored_record! {
    /// Why a port was reserved, beside the reservation's columns.
    PortRecord(StoredPort) in ports.record;
    samples = reasons();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredPort {
    reason: Option<String>,
}

fn reasons() -> Vec<StoredPort> {
    vec![
        StoredPort {
            reason: Some("Serve the API".into()),
        },
        StoredPort { reason: None },
    ]
}
