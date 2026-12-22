pub mod catch_up;
pub mod changes;
pub mod cursors;
pub mod records;
pub mod replica;

use records::{Record, RecordKey};

#[derive(Debug, Clone)]
pub enum Update {
    /// Every record the subscription covers, as it is now. `resynced` marks
    /// a snapshot after a reconnect, which replaces everything known before:
    /// a record it lacks was removed meanwhile.
    Snapshot {
        records: Vec<Record>,
        resynced: bool,
    },
    Changed(Box<Record>),
    Removed(RecordKey),
}
