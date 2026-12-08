//! The preparation of migration 452. A progress event's `current` names the
//! step under way by its number, counted from 1, where earlier releases
//! recorded its position, counted from 0.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;

use crate::log::{self, EntryClass};

pub(super) fn number_steps(db: &Connection) -> Result<()> {
    log::rewrite(db, EntryClass::Journal, |kind, body| {
        Ok(numbered(kind, body))
    })
}

/// `body` with its current step's position made its number, or none for an
/// event that records no position.
fn numbered(kind: Option<&str>, mut body: Value) -> Option<Value> {
    if kind != Some("progress_changed") {
        return None;
    }
    let current = body.pointer_mut("/progress/current")?;
    *current = (current.as_u64()? + 1).into();
    Some(body)
}
