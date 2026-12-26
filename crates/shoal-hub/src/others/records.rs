use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::records::RecordKey;
use shoal_store::{
    Key, State, Write,
    kinds::{Index, OnRemove, Reference},
};

use crate::{kept_messages::Kept, time::UnixTime};

shoal_store::stored_record! {
    /// Another machine's record, as the hub sent it.
    pub(crate) OtherRecordKind(StoredRecord) kind hub_other_records {
        const REFERENCES: &'static [Reference<StoredRecord>] = &[Reference::kind::<OtherSourceKind>(
            "machine",
            |record| Some(Key::new(record.machine.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredRecord>] = &[RECORDS_OF];

        fn key(record: &StoredRecord) -> Key {
            record_key(&record.machine, &record.kind, &record.id)
        }
    }
    schema = crate::SCHEMA;
    writer = RecordWriter;
    samples = tests::records();
}

shoal_store::stored_record! {
    /// How far the stored records hold another machine's.
    pub(crate) OtherSourceKind(StoredSource) kind hub_other_sources {
        fn key(source: &StoredSource) -> Key {
            Key::new(source.machine.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = SourceWriter;
    samples = tests::sources();
}

const RECORDS_OF: Index<StoredRecord> = Index {
    name: "by_machine",
    key: |record| Some(Key::new(record.machine.as_str())),
};

fn record_key(machine: &MemberId, kind: &str, id: &str) -> Key {
    Key::of(&[machine.as_str(), kind, id])
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRecord {
    pub(crate) machine: MemberId,
    pub(crate) kind: String,
    pub(crate) id: String,
    /// The [`Member`](shoal_protocol::subscriptions::changes::Member).
    pub(crate) member: Kept,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredSource {
    pub(crate) machine: MemberId,
    /// The [`Cursor`](shoal_protocol::subscriptions::cursors::Cursor) in
    /// the hub's numbering through which the records hold the machine's;
    /// none while the store keeps only outlines of its spaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cursor: Option<Kept>,
    /// When the records were last current, which trails while they are.
    pub(crate) last_current: UnixTime,
}

impl StoredRecord {
    pub(crate) fn kept(machine: &MemberId, key: RecordKey, member: Kept) -> Self {
        Self {
            machine: machine.clone(),
            kind: key.kind.as_str().to_owned(),
            id: key.id,
            member,
        }
    }
}

pub(crate) fn sources(state: &State) -> impl Iterator<Item = &StoredSource> {
    state.all::<OtherSourceKind>()
}

pub(crate) fn source<'a>(state: &'a State, machine: &MemberId) -> Option<&'a StoredSource> {
    state.get::<OtherSourceKind>(&Key::new(machine.as_str()))
}

pub(crate) fn of<'a>(
    state: &'a State,
    machine: &MemberId,
) -> impl Iterator<Item = &'a StoredRecord> {
    state.find::<OtherRecordKind>(&RECORDS_OF, &Key::new(machine.as_str()))
}

pub(crate) fn put_record(tx: &Write<'_>, record: StoredRecord) {
    tx.put(&RecordWriter::new(), record);
}

pub(crate) fn remove_record(tx: &Write<'_>, machine: &MemberId, key: &RecordKey) {
    let key = record_key(machine, key.kind.as_str(), &key.id);
    tx.remove(&RecordWriter::new(), &key);
}

pub(crate) fn remove_records(tx: &Write<'_>, machine: &MemberId) {
    for record in of(&tx.state(), machine) {
        tx.remove(
            &RecordWriter::new(),
            &record_key(machine, &record.kind, &record.id),
        );
    }
}

pub(crate) fn put_source(tx: &Write<'_>, source: StoredSource) {
    tx.put(&SourceWriter::new(), source);
}

/// Remove how far the store holds `machine`, with its records and
/// outlines.
pub(crate) fn remove_source(tx: &Write<'_>, machine: &MemberId) {
    tx.remove(&SourceWriter::new(), &Key::new(machine.as_str()));
}

#[cfg(test)]
pub(crate) mod tests;
