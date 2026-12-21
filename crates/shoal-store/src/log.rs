use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde::{Serialize, de::DeserializeOwned};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

pub(crate) use forget::mark_forgotten;
pub use forget::{forget_state, forgotten};
pub use pack::pack;
#[cfg(test)]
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

/// A reader that resumes within it reads the rows, and older history is
/// packed into blocks.
pub const RESUME_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

pub enum Change<'a, T> {
    /// The whole new value of the record.
    Put {
        kind: &'a str,
        key: &'a str,
        value: &'a T,
    },
    Remove {
        kind: &'a str,
        key: &'a str,
    },
    Journal {
        kind: &'a str,
        value: &'a T,
    },
    Edit(&'a T),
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

pub struct NewEntry<'a, T> {
    pub at: UnixTime,
    pub space: Option<&'a SpaceId>,
    /// The record ID of the thread it concerns, in `space`.
    pub thread: Option<i64>,
    pub change: Change<'a, T>,
}

/// It commits with the transaction's other changes.
pub fn append<T: Serialize>(tx: &Write<'_>, entry: &NewEntry<'_, T>) -> Result<Sequence> {
    append_on(tx, entry)
}

/// Before compression, which a body's limit bounds, for the tests of what
/// sizes a body.
#[cfg(any(test, feature = "test-support"))]
pub fn packed_length<T: Serialize>(value: &T) -> Result<usize> {
    Ok(bodies::packed(value)?.len())
}

/// Writes inside the statement that fired the trigger.
pub(crate) fn append_on<T: Serialize>(
    tx: &Connection,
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
    insert(tx, &header, body.as_ref())
}

/// Every schema's migration may write them, to move the history its own
/// tables kept into the log.
pub const TABLES: [&str; 4] = ["log", "log_blocks", "log_block_kinds", "dictionaries"];

pub(crate) enum Packed {
    Put(Vec<u8>),
    Remove,
}

pub(crate) struct Appended {
    pub sequence: Sequence,
    pub bytes: u64,
}

/// A write's commit and a migration that moves a table into records run it
/// in the transaction `db` holds open.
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
    let sequence = insert(db, &header, body.as_ref())?;
    let bytes = body.map_or(0, |body| body.bytes.len() as u64);
    Ok(Appended { sequence, bytes })
}

struct Appending<'a> {
    at: UnixTime,
    class: EntryClass,
    kind: Option<&'a str>,
    key: Option<&'a str>,
    space: Option<&'a SpaceId>,
    thread: Option<i64>,
}

fn insert(
    db: &Connection,
    header: &Appending<'_>,
    body: Option<&bodies::Stored>,
) -> Result<Sequence> {
    (db.prepare_cached(
        "INSERT INTO log(at,class,kind,key,space,thread,dictionary,compressed,body)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
    )?)
    .execute(params![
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

/// The one change to what an entry says within the resume window, which a
/// journaled creation takes once setup records its base. An entry a block
/// keeps is left as it is.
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub class: EntryClass,
    pub kind: Option<String>,
    pub key: Option<String>,
    pub space: Option<SpaceId>,
    pub thread: Option<i64>,
    pub dictionary: Option<i64>,
    pub compressed: bool,
    /// Its body is then compressed with the block's other entries.
    pub block: Option<i64>,
}

/// A remove lacks a body.
pub struct Entry {
    pub header: Header,
    pub body: Option<Body>,
}

/// Decompressed MessagePack with named fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body(Vec<u8>);

impl Body {
    pub fn decode<T: DeserializeOwned>(&self) -> Result<T> {
        rmp_serde::from_slice(&self.0).context("decode a change log entry's body")
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// Whatever type wrote it, for people to read.
    pub fn json(&self) -> Result<serde_json::Value> {
        self.decode::<json::Json>().map(|json| json.0)
    }
}

/// The first `limit` in its order between `after` and `before`.
#[derive(Debug, Clone)]
pub struct Query {
    pub after: Sequence,
    /// None reads to the last.
    pub before: Option<Sequence>,
    pub space: Option<SpaceId>,
    pub class: Option<EntryClass>,
    /// None returns every kind, and entries without one.
    pub kinds: Option<Vec<String>>,
    pub since: Option<UnixTime>,
    pub until: Option<UnixTime>,
    pub order: Order,
    pub limit: u32,
}

impl Query {
    /// Of every space, class, kind and time, oldest first.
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

    /// Of every space, class, kind and time, newest first.
    pub fn newest(limit: u32) -> Self {
        Self {
            order: Order::NewestFirst,
            ..Self::after(Sequence::START, limit)
        }
    }

    /// Whether the read returns an entry with `header`, by what the header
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

/// Decides which entries its limit keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    OldestFirst,
    NewestFirst,
}

#[cfg(test)]
mod tests;
