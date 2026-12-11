//! The preparation of migration 471. A command's run records how it ended
//! as its `end`, where earlier releases recorded whether it ran `whole`.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::log::{self, EntryClass};

pub(super) fn name_run_ends(db: &Connection) -> Result<()> {
    log::rewrite(db, EntryClass::Journal, |kind, body| {
        Ok(with_end(kind, body))
    })
}

/// `body` with its run's `whole` made its `end`, or none for an event that
/// records no run.
fn with_end(kind: Option<&str>, mut body: Value) -> Option<Value> {
    if kind != Some("command_ran") {
        return None;
    }
    let run = body.get_mut("command")?.as_object_mut()?;
    let end = if run.get("whole")?.as_bool()? {
        "finished"
    } else {
        "stopped"
    };
    run.remove("whole");
    run.insert("end".to_owned(), json!(end));
    Some(body)
}
