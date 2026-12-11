//! The IDs a record kind numbers its records with, in place of a table's
//! `AUTOINCREMENT`: each is greater than every ID the kind gave before,
//! so a record that goes never leaves its ID to another.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::kinds::{Key, Kind, Writer};
use crate::state::State;
use crate::write::Write;

crate::stored_record! {
    /// The last ID a kind gave one of its records.
    pub(crate) LastIdKind(LastId) kind last_ids {
        fn key(last: &LastId) -> Key {
            Key::new(last.kind.as_str())
        }
    }
    schema = crate::CORE;
    writer = LastIdWriter;
    samples = tests::last_ids();
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct LastId {
    /// The kind that gave it.
    kind: String,
    id: i64,
}

/// The next ID of a record of the kind `W` writes, which only the kind's
/// owner takes, as it alone makes `W`.
pub fn next<W: Writer>(tx: &Write<'_>, _writer: &W) -> i64 {
    let kind = <W::Kind as Kind>::NAME;
    let id = last::<W::Kind>(&tx.state()) + 1;
    let kind = kind.to_owned();
    tx.put(&LastIdWriter::new(), LastId { kind, id });
    id
}

/// The last ID the kind `K` gave, even to a record that has gone: every
/// record it numbers later has a greater one.
pub fn last<K: Kind>(state: &State) -> i64 {
    let last = state.get::<LastIdKind>(&Key::new(K::NAME));
    last.map_or(0, |last| last.id)
}

/// Append the last ID of `kind` in a migration that moves a table into the
/// kind, so that it goes on from `last`, the last ID the table's
/// `AUTOINCREMENT` gave. The record takes the shape the IDs had at core
/// migration 453, as a migration's records do.
pub fn moved(db: &rusqlite::Connection, kind: &str, last: i64) -> anyhow::Result<()> {
    let record = serde_json::json!({ "kind": kind, "id": last });
    crate::kinds::put_moved(db, LastIdKind::NAME, &Key::new(kind), None, &record)
}

#[cfg(test)]
mod tests;
