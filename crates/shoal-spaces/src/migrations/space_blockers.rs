//! The Rust of the migrations that take space blockers off the forge.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use shoal_store::kinds::{kept_moved, remove_moved};

/// The kinds that kept the dependency writes and removals of space
/// blockers.
const DEPENDENCY_KINDS: [&str; 2] = ["blocker_dependency_writes", "blocker_dependency_removals"];

/// Remove every record of the dependency writes and removals Shoal had
/// queued for space blockers.
pub(super) fn forget_dependency_writes(db: &Connection) -> Result<()> {
    for kind in DEPENDENCY_KINDS {
        for (key, _) in kept_moved::<Value>(db, kind)? {
            remove_moved(db, kind, &key, None)?;
        }
    }
    Ok(())
}
