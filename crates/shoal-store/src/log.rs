//! The store's change log: entries a write appends in its transaction, and
//! the reads of them in order. `docs/design/daemon.md`, under Change log,
//! says what it keeps and how it encodes their bodies.
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde::{Serialize, de::DeserializeOwned};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

pub(crate) use forget::mark_forgotten;
pub use forget::{forget_state, forgotten};
pub use pack::pack;
pub(crate) use pack::pack_all;
pub use read::{entries, entries_at, entry, first_sequence, headers, last_sequence};
pub use remove::{remove, remove_stream};
pub(crate) use rewrite::rewrite;
pub use shoal_protocol::change_log::{EntryClass, Sequence};

use crate::Write;

mod blocks;
mod bodies;
pub(crate) mod dictionaries;
pub(crate) mod forget;
mod frames;
mod json;
mod pack;
mod read;
mod remove;
mod rewrite;

/// How long the log keeps each entry as it was appended, one row each: a
/// reader that resumes within it reads the rows, and older history is
/// packed into blocks.
pub const RESUME_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

/// What an entry records.
pub enum Change<'a, T> {
    /// The whole new value of the record of `kind` that `key` names.
    Put {
        kind: &'a str,
        key: &'a str,
        value: &'a T,
    },
    /// The removal of the record of `kind` that `key` names.
    Remove {
        kind: &'a str,
        key: &'a str,
    },
    /// An event of the journal, of the kind its body records.
    Journal {
        kind: &'a str,
        value: &'a T,
    },
    Edit(&'a T),
    /// A model response's usage.
    Usage(&'a T),
}

impl<T> Change<'_, T> {
    fn class(&self) -> EntryClass {
        match self {
            Self::Put { .. } | Self::Remove { .. } => EntryClass::State,
            Self::Journal { .. } => EntryClass::Journal,
            Self::Edit(_) => EntryClass::Edit,
            Self::Usage(_) => EntryClass::Usage,
        }
    }

    /// The entry's kind, and the key of the record a state entry changes.
    fn record(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Put { kind, key, .. } | Self::Remove { kind, key } => (Some(kind), Some(key)),
            Self::Journal { kind, .. } => (Some(kind), None),
            Self::Edit(_) | Self::Usage(_) => (None, None),
        }
    }

    fn value(&self) -> Option<&T> {
        match self {
            Self::Put { value, .. }
            | Self::Journal { value, .. }
            | Self::Edit(value)
            | Self::Usage(value) => Some(value),
            Self::Remove { .. } => None,
        }
    }
}

/// An entry to append.
pub struct NewEntry<'a, T> {
    pub at: UnixTime,
    pub space: Option<&'a SpaceId>,
    /// The record ID of the thread it concerns, in `space`.
    pub thread: Option<i64>,
    pub change: Change<'a, T>,
}

/// Append `entry` in `tx`, so it commits with the transaction's other
/// changes, and return its sequence number.
pub fn append<T: Serialize>(tx: &Write<'_>, entry: &NewEntry<'_, T>) -> Result<Sequence> {
    append_on(tx, entry)
}

/// How many bytes `value` takes as a body before compression, which a
/// body's limit bounds, for the tests of what sizes a body.
#[cfg(any(test, feature = "test-support"))]
pub fn packed_length<T: Serialize>(value: &T) -> Result<usize> {
    Ok(bodies::packed(value)?.len())
}

/// [`append`] on the connection a trigger's function receives, which writes
/// inside the statement that fired it.
pub(crate) fn append_on<T: Serialize>(
    tx: &Connection,
    entry: &NewEntry<'_, T>,
) -> Result<Sequence> {
    insert_entry(tx, None, entry)
}

/// Append `entry` as entry `sequence`, for a migration that moves history
/// into the log under the numbers its readers resume after.
pub(crate) fn append_at<T: Serialize>(
    tx: &Connection,
    sequence: Sequence,
    entry: &NewEntry<'_, T>,
) -> Result<Sequence> {
    insert_entry(tx, Some(sequence), entry)
}

/// The tables that keep the log. Every schema's migration may write them,
/// to move the history its own tables kept into the log.
pub const TABLES: [&str; 4] = ["log", "log_blocks", "log_block_kinds", "dictionaries"];

/// What a migration of another schema calls to move the history its
/// tables kept into the log, in its own transaction.
pub mod migrating {
    use anyhow::Result;
    use rusqlite::Connection;
    use serde::Serialize;
    use shoal_protocol::time::UnixTime;

    use super::{NewEntry, Sequence};

    /// Store the shipped dictionaries, which the store inserts only once
    /// it has migrated, before the first [`append`]. Those of usage wait
    /// for the core migration that lets the log keep it.
    pub fn prepare(db: &Connection) -> Result<()> {
        super::dictionaries::insert_shipped_of(db, super::dictionaries::BEFORE_USAGE)
    }

    /// Append `entry` under the next sequence number.
    pub fn append<T: Serialize>(db: &Connection, entry: &NewEntry<'_, T>) -> Result<Sequence> {
        super::insert_entry(db, None, entry)
    }

    /// Pack every day of history that has wholly left the resume window
    /// at `now`, as the sweep would.
    pub fn pack(db: &Connection, now: UnixTime) -> Result<()> {
        super::pack_all(db, now)
    }
}

/// Store `entry` under `sequence`, or under the next number without one.
fn insert_entry<T: Serialize>(
    tx: &Connection,
    sequence: Option<Sequence>,
    entry: &NewEntry<'_, T>,
) -> Result<Sequence> {
    let class = entry.change.class();
    let (kind, key) = entry.change.record();
    let body = (entry.change.value())
        .map(|value| bodies::encode(class, value))
        .transpose()?;
    let header = Appending {
        at: entry.at,
        class,
        kind,
        key,
        space: entry.space,
        thread: entry.thread,
    };
    insert(tx, sequence, &header, body.as_ref())
}

/// A state entry's change, its record already encoded as MessagePack.
pub(crate) enum Packed {
    Put(Vec<u8>),
    Remove,
}

/// An entry appended, with the bytes its stored body takes.
pub(crate) struct Appended {
    pub sequence: Sequence,
    pub bytes: u64,
}

/// Append the state entry that `change`s the record `key` of `kind`, in
/// the transaction `db` holds open, which a write's commit and a
/// migration that moves a table into records run.
pub(crate) fn append_state(
    db: &Connection,
    at: UnixTime,
    space: Option<&SpaceId>,
    kind: &str,
    key: &str,
    change: Packed,
) -> Result<Appended> {
    let body = match change {
        Packed::Put(packed) => Some(bodies::store(EntryClass::State, packed)?),
        Packed::Remove => None,
    };
    let header = Appending {
        at,
        class: EntryClass::State,
        kind: Some(kind),
        key: Some(key),
        space,
        thread: None,
    };
    let sequence = insert(db, None, &header, body.as_ref())?;
    let bytes = body.map_or(0, |body| body.bytes.len() as u64);
    Ok(Appended { sequence, bytes })
}

/// What an appended entry's header holds.
struct Appending<'a> {
    at: UnixTime,
    class: EntryClass,
    kind: Option<&'a str>,
    key: Option<&'a str>,
    space: Option<&'a SpaceId>,
    thread: Option<i64>,
}

/// Insert the entry `header` heads, with `body`, under `sequence` or else
/// the next number, and return its sequence number.
fn insert(
    db: &Connection,
    sequence: Option<Sequence>,
    header: &Appending<'_>,
    body: Option<&bodies::Stored>,
) -> Result<Sequence> {
    (db.prepare_cached(
        "INSERT INTO log(sequence,at,class,kind,key,space,thread,dictionary,compressed,body)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
    )?)
    .execute(params![
        sequence,
        header.at,
        header.class,
        header.kind,
        header.key,
        header.space,
        header.thread,
        body.and_then(|body| body.dictionary),
        body.is_some_and(|body| body.compressed),
        body.map(|body| &body.bytes),
    ])
    .context("append to the change log")?;
    Ok(Sequence::new(db.last_insert_rowid()))
}

/// Store `value` as the body of entry `sequence`, of `class`, while a row
/// keeps it: the one change to what an entry says within the resume
/// window, which a journaled creation takes once setup records its base.
/// An entry a block keeps is left as it is.
pub(crate) fn replace_row_body<T: Serialize>(
    tx: &Connection,
    sequence: Sequence,
    class: EntryClass,
    value: &T,
) -> Result<()> {
    let body = bodies::encode(class, value)?;
    tx.execute(
        "UPDATE log SET dictionary=?3,compressed=?4,body=?5 WHERE sequence=?1 AND class=?2",
        params![
            sequence,
            class,
            body.dictionary,
            body.compressed,
            body.bytes
        ],
    )?;
    Ok(())
}

/// What an entry's header records: everything but its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub class: EntryClass,
    pub kind: Option<String>,
    pub key: Option<String>,
    pub space: Option<SpaceId>,
    pub thread: Option<i64>,
    /// The dictionary its stored body was compressed against.
    pub dictionary: Option<i64>,
    pub compressed: bool,
    /// The block that keeps the entry, once it is packed. Its body is then
    /// compressed with the block's other entries.
    pub block: Option<i64>,
}

/// An entry with its body, which a remove lacks.
pub struct Entry {
    pub header: Header,
    pub body: Option<Body>,
}

/// A body as its writer encoded it, decompressed: MessagePack with named
/// fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body(Vec<u8>);

impl Body {
    pub fn decode<T: DeserializeOwned>(&self) -> Result<T> {
        rmp_serde::from_slice(&self.0).context("decode a change log entry's body")
    }

    /// The body's MessagePack.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// The body as JSON, whatever type wrote it, for people to read.
    pub fn json(&self) -> Result<serde_json::Value> {
        self.decode::<json::Json>().map(|json| json.0)
    }
}

/// Which entries a read returns: the first `limit` in its order between
/// `after` and `before`, of the space, class, kinds and times it names.
#[derive(Debug, Clone)]
pub struct Query {
    pub after: Sequence,
    /// The entry the read ends before; none reads to the last.
    pub before: Option<Sequence>,
    pub space: Option<SpaceId>,
    pub class: Option<EntryClass>,
    /// The kinds of the entries it returns; none returns every kind, and
    /// entries without one.
    pub kinds: Option<Vec<String>>,
    /// The earliest time an entry it returns was appended at.
    pub since: Option<UnixTime>,
    /// The time the entries it returns were appended before.
    pub until: Option<UnixTime>,
    pub order: Order,
    pub limit: u32,
}

impl Query {
    /// The first `limit` entries after `after`, of every space, class, kind
    /// and time, oldest first.
    pub fn after(after: Sequence, limit: u32) -> Self {
        Self {
            after,
            before: None,
            space: None,
            class: None,
            kinds: None,
            since: None,
            until: None,
            order: Order::OldestFirst,
            limit,
        }
    }

    /// The newest `limit` entries, of every space, class, kind and time,
    /// newest first.
    pub fn newest(limit: u32) -> Self {
        Self {
            order: Order::NewestFirst,
            ..Self::after(Sequence::START, limit)
        }
    }

    /// Whether the read returns an entry with `header`, by what its header
    /// holds beyond the space and class of a block.
    fn admits(&self, header: &Header) -> bool {
        let kind = header.kind.as_deref();
        header.sequence > self.after
            && self.before.is_none_or(|before| header.sequence < before)
            && (self.kinds.as_ref())
                .is_none_or(|kinds| kind.is_some_and(|kind| kinds.iter().any(|k| k == kind)))
            && self.since.is_none_or(|since| header.at >= since)
            && self.until.is_none_or(|until| header.at < until)
    }
}

/// The order in which a read returns entries, and so which of them its
/// limit keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    OldestFirst,
    NewestFirst,
}

#[cfg(test)]
mod tests;
