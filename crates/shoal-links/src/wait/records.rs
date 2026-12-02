//! The records that watch cursors and background polls keep of the items
//! spaces follow, which `shoal-forge` shapes: what a watch or a poll last
//! saw of an item, and the updates a watch delivered that wait for their
//! acknowledgement.
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::updates::Update;

shoal_store::stored_record! {
    /// What a space's watch saw of an item, as its cursor keeps it.
    pub CursorRecord(WatchRecord) in pr_activity.record;
    schema = crate::SCHEMA;
    samples = tests::watch_records();
}

shoal_store::stored_record! {
    /// The updates a space's watch delivered that wait for their
    /// acknowledgement.
    pub PendingUpdates(Vec<Update>) in pending_updates.updates;
    schema = crate::SCHEMA;
    samples = tests::pending_updates();
}

shoal_store::stored_record! {
    /// What the background poll last saw of an item a space follows.
    pub ObservedItem(Snapshot) in space_item_activity.record;
    schema = crate::SCHEMA;
    samples = tests::snapshots();
}

#[cfg(test)]
mod tests;
