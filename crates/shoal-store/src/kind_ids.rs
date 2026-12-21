//! Each ID is greater than every ID the kind gave before, so a record that
//! goes never leaves its ID to another.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::kinds::{Key, Kind, Writer};
use crate::state::State;
use crate::write::Write;

crate::stored_record! {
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
    kind: String,
    id: i64,
}

/// Only the kind's owner takes it, as it alone makes `W`.
pub fn next<W: Writer>(tx: &Write<'_>, _writer: &W) -> i64 {
    let kind = <W::Kind as Kind>::NAME;
    let id = last::<W::Kind>(&tx.state()) + 1;
    let kind = kind.to_owned();
    tx.put(&LastIdWriter::new(), LastId { kind, id });
    id
}

/// Counts the IDs of records that have gone.
pub fn last<K: Kind>(state: &State) -> i64 {
    let last = state.get::<LastIdKind>(&Key::new(K::NAME));
    last.map_or(0, |last| last.id)
}

/// Appends the kind's last ID so that it goes on from `last`, the last ID the
/// table's `AUTOINCREMENT` gave.
pub fn moved(db: &rusqlite::Connection, kind: &str, last: i64) -> anyhow::Result<()> {
    let record = serde_json::json!({ "kind": kind, "id": last });
    crate::kinds::put_moved(db, LastIdKind::NAME, &Key::new(kind), None, &record)
}

#[cfg(test)]
mod tests;
