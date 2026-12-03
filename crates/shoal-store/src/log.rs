//! The store's change log: entries a write appends in its transaction, and
//! the reads of them in order. `docs/design/daemon.md`, under Change log,
//! says what it keeps and how it encodes their bodies.
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Serialize, de::DeserializeOwned};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

pub use shoal_protocol::change_log::{EntryClass, Sequence};

use crate::Write;

mod bodies;
pub(crate) mod dictionaries;
mod frames;
mod json;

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
    Journal(&'a T),
    Edit(&'a T),
}

impl<T> Change<'_, T> {
    fn class(&self) -> EntryClass {
        match self {
            Self::Put { .. } | Self::Remove { .. } => EntryClass::State,
            Self::Journal(_) => EntryClass::Journal,
            Self::Edit(_) => EntryClass::Edit,
        }
    }

    /// The kind and key of the record a state entry changes.
    fn record(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Put { kind, key, .. } | Self::Remove { kind, key } => (Some(kind), Some(key)),
            Self::Journal(_) | Self::Edit(_) => (None, None),
        }
    }

    fn value(&self) -> Option<&T> {
        match self {
            Self::Put { value, .. } | Self::Journal(value) | Self::Edit(value) => Some(value),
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
    let class = entry.change.class();
    let (kind, key) = entry.change.record();
    let body = (entry.change.value())
        .map(|value| bodies::encode(class, value))
        .transpose()?;
    tx.execute(
        "INSERT INTO log(at,class,kind,key,space,thread,dictionary,compressed,body)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            entry.at,
            class,
            kind,
            key,
            entry.space,
            entry.thread,
            body.as_ref().and_then(|body| body.dictionary),
            body.as_ref().is_some_and(|body| body.compressed),
            body.as_ref().map(|body| &body.bytes),
        ],
    )
    .context("append to the change log")?;
    Ok(Sequence::new(tx.last_insert_rowid()))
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

    /// The body as JSON, whatever type wrote it, for people to read.
    pub fn json(&self) -> Result<serde_json::Value> {
        self.decode::<json::Json>().map(|json| json.0)
    }
}

/// Which entries a read returns: the first `limit` after `after`, of the
/// space and class it names, oldest first.
#[derive(Debug, Clone)]
pub struct Query {
    pub after: Sequence,
    pub space: Option<SpaceId>,
    pub class: Option<EntryClass>,
    pub limit: u32,
}

/// The headers of the entries `query` returns, which a reader that skips
/// bodies, such as a replay, reads without decoding them.
pub fn headers(db: &Connection, query: &Query) -> Result<Vec<Header>> {
    let rows = select(db, query, Columns::Headers)?;
    Ok(rows.into_iter().map(|(header, _)| header).collect())
}

/// The entries `query` returns, with their bodies decompressed.
pub fn entries(db: &Connection, query: &Query) -> Result<Vec<Entry>> {
    let rows = select(db, query, Columns::Bodies)?;
    (rows.into_iter())
        .map(|(header, stored)| {
            let body = (stored)
                .map(|stored| bodies::decode(db, &header, stored))
                .transpose()?;
            Ok(Entry {
                header,
                body: body.map(Body),
            })
        })
        .collect()
}

/// The sequence number of the last entry appended, which a retention that
/// removes the entry keeps; [`Sequence::START`] before the first.
pub fn last_sequence(db: &Connection) -> Result<Sequence> {
    let last: Option<i64> = (db.query_row(
        "SELECT seq FROM sqlite_sequence WHERE name='log'",
        [],
        |row| row.get(0),
    ))
    .optional()?;
    Ok(last.map_or(Sequence::START, Sequence::new))
}

/// Which columns a read selects.
enum Columns {
    Headers,
    Bodies,
}

/// The header and stored body of each entry `query` returns, the body
/// only when `columns` selects it.
fn select(
    db: &Connection,
    query: &Query,
    columns: Columns,
) -> Result<Vec<(Header, Option<Vec<u8>>)>> {
    let mut statement = db.prepare_cached(&select_sql(query, columns))?;
    let rows = statement.query_map(
        params![query.after, query.space, query.class, query.limit],
        |row| Ok((header(row)?, row.get(9)?)),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The SQL of [`select`], which binds `query`'s fields in their order.
fn select_sql(query: &Query, columns: Columns) -> String {
    let body = match columns {
        Columns::Headers => "NULL",
        Columns::Bodies => "body",
    };
    // A space's entries read by its index, one class's by theirs, and the
    // others in sequence order.
    let space = match query.space {
        Some(_) => "space=?2",
        None => "?2 IS NULL",
    };
    let class = match query.class {
        Some(_) => "class=?3",
        None => "?3 IS NULL",
    };
    format!(
        "SELECT sequence,at,class,kind,key,space,thread,dictionary,compressed,{body} FROM log
            WHERE {space} AND {class} AND sequence>?1
            ORDER BY sequence LIMIT ?4"
    )
}

fn header(row: &Row<'_>) -> rusqlite::Result<Header> {
    Ok(Header {
        sequence: row.get(0)?,
        at: row.get(1)?,
        class: row.get(2)?,
        kind: row.get(3)?,
        key: row.get(4)?,
        space: row.get(5)?,
        thread: row.get(6)?,
        dictionary: row.get(7)?,
        compressed: row.get(8)?,
    })
}

#[cfg(test)]
mod tests;
