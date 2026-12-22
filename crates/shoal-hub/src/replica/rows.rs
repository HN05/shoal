use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        cursors::{Cursor, LogId},
        records::RecordKey,
    },
};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::kept_messages::{self, Kept};
use crate::members::record::HubMemberKind;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A machine's latest change of one of its records, as it sent it.
    pub(crate) ReplicaRowKind(StoredRow) kind hub_replica_rows {
        const REFERENCES: &'static [Reference<StoredRow>] = &[Reference::kind::<HubMemberKind>(
            "machine",
            |row| Some(Key::new(row.machine.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredRow>] = &[ROWS_OF];

        fn key(row: &StoredRow) -> Key {
            row_key(&row.machine, &row.kind, &row.id)
        }
    }
    schema = crate::SCHEMA;
    writer = RowWriter;
    samples = tests::rows();
}

shoal_store::stored_record! {
    /// How far the rows hold a machine's records.
    pub(crate) ReplicaSourceKind(StoredSource) kind hub_replica_sources {
        const REFERENCES: &'static [Reference<StoredSource>] = &[Reference::kind::<HubMemberKind>(
            "machine",
            |source| Some(Key::new(source.machine.as_str())),
            OnRemove::Cascade,
        )];

        fn key(source: &StoredSource) -> Key {
            Key::new(source.machine.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = SourceWriter;
    samples = tests::sources();
}

shoal_store::stored_record! {
    /// The log that numbers the rows' changes.
    pub(crate) ReplicaLogKind(StoredLog) kind hub_replica_log {
        fn key(_: &StoredLog) -> Key {
            Key::new(LOG)
        }
    }
    schema = crate::SCHEMA;
    writer = LogWriter;
    samples = tests::logs();
}

const LOG: &str = "log";

pub(crate) const ROWS_OF: Index<StoredRow> = Index {
    name: "by_machine",
    key: |row| Some(Key::new(row.machine.as_str())),
};

fn row_key(machine: &MemberId, kind: &str, id: &str) -> Key {
    Key::of(&[machine.as_str(), kind, id])
}

/// The key's kind and ID stay apart from the change, so a release reads
/// which record a row holds whichever release sent it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRow {
    pub(crate) machine: MemberId,
    pub(crate) kind: String,
    pub(crate) id: String,
    /// The [`Change`](shoal_protocol::subscriptions::changes::Change) its
    /// machine sent last: the record, or its removal.
    pub(crate) change: Kept,
    /// When the hub recorded the removal, which it forgets a day later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) removed_at: Option<UnixTime>,
    /// The number the hub's log gave the row's last change.
    pub(crate) sequence: Sequence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSource {
    pub(crate) machine: MemberId,
    /// The [`Cursor`] of the machine's own log through which the rows hold
    /// its records; none until its first snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pushed: Option<Kept>,
    /// The hub forgot the machine's removals numbered up to here.
    pub(crate) expired_through: Sequence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredLog {
    pub(crate) log: LogId,
    /// The release that took the log. Another release numbers the rows in
    /// a log of its own.
    pub(crate) release: String,
    /// The number the log gave the last change.
    pub(crate) through: Sequence,
}

impl StoredRow {
    /// The row of the change to the record `key` that `change` keeps.
    pub(crate) fn kept(
        machine: &MemberId,
        key: RecordKey,
        change: Kept,
        removed_at: Option<UnixTime>,
        sequence: Sequence,
    ) -> Self {
        Self {
            machine: machine.clone(),
            kind: key.kind.as_str().to_owned(),
            id: key.id,
            change,
            removed_at,
            sequence,
        }
    }

    /// The key of the record the row holds; none for a kind this release
    /// lacks.
    pub(crate) fn record_key(&self) -> Option<RecordKey> {
        let kind = serde_json::Value::String(self.kind.clone());
        Some(RecordKey {
            kind: serde_json::from_value(kind).ok()?,
            id: self.id.clone(),
        })
    }

    /// Whether the row holds the record's removal, rather than the record.
    pub(crate) fn removed(&self) -> bool {
        self.removed_at.is_some()
    }
}

impl StoredSource {
    pub(crate) fn pushed(&self) -> Option<Cursor> {
        kept_messages::take(self.pushed.as_ref()?).ok()
    }
}

/// The rows of `machine`.
pub(crate) fn of<'a>(state: &'a State, machine: &MemberId) -> impl Iterator<Item = &'a StoredRow> {
    state.find::<ReplicaRowKind>(&ROWS_OF, &Key::new(machine.as_str()))
}

/// The row of `machine` that holds the record `kind` `id`.
pub(crate) fn row<'a>(
    state: &'a State,
    machine: &MemberId,
    kind: &str,
    id: &str,
) -> Option<&'a StoredRow> {
    state.get::<ReplicaRowKind>(&row_key(machine, kind, id))
}

pub(crate) fn source(state: &State, machine: &MemberId) -> Option<StoredSource> {
    state
        .get::<ReplicaSourceKind>(&Key::new(machine.as_str()))
        .cloned()
}

/// The hub's log and the number of its last change. A log another
/// release wrote counts as none.
pub(crate) fn log(state: &State) -> Option<(LogId, Sequence)> {
    let stored = state.get::<ReplicaLogKind>(&Key::new(LOG))?;
    (stored.release == kept_messages::RELEASE).then(|| (stored.log.clone(), stored.through))
}

/// The hub's log, which this takes anew when it has none of this release.
pub(crate) fn log_or_new(tx: &Write<'_>) -> Result<(LogId, Sequence)> {
    let state = tx.state();
    if let Some(log) = log(&state) {
        return Ok(log);
    }
    let through = (state.get::<ReplicaLogKind>(&Key::new(LOG)))
        .map_or(Sequence::START, |stored| stored.through);
    let log = LogId::generate();
    put_log(tx, &log, through);
    Ok((log, through))
}

pub(crate) fn put_log(tx: &Write<'_>, log: &LogId, through: Sequence) {
    let stored = StoredLog {
        log: log.clone(),
        release: kept_messages::RELEASE.to_owned(),
        through,
    };
    tx.put(&LogWriter::new(), stored);
}

pub(crate) fn put_row(tx: &Write<'_>, row: StoredRow) {
    tx.put(&RowWriter::new(), row);
}

pub(crate) fn remove_row(tx: &Write<'_>, row: &StoredRow) {
    tx.remove(
        &RowWriter::new(),
        &row_key(&row.machine, &row.kind, &row.id),
    );
}

pub(crate) fn put_source(tx: &Write<'_>, source: StoredSource) {
    tx.put(&SourceWriter::new(), source);
}

pub(crate) fn remove_source(tx: &Write<'_>, machine: &MemberId) {
    tx.remove(&SourceWriter::new(), &Key::new(machine.as_str()));
}

#[cfg(test)]
mod tests;
