//! Reads of the log's entries in sequence order, from the rows of its tail
//! and the blocks of its older history alike.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{Body, Entry, Header, Query, Sequence, blocks, bodies};

/// An entry a read found, with its body as the log keeps it.
pub(super) struct Found {
    pub header: Header,
    pub body: Option<Kept>,
}

/// A body as a read finds it.
pub(super) enum Kept {
    /// As its row stores it, which may be compressed on its own.
    Row(Vec<u8>),
    /// MessagePack, out of the block that held it.
    Unpacked(Vec<u8>),
}

impl Found {
    /// The entry, its body decompressed against the dictionary `db` keeps.
    fn entry(self, db: &Connection) -> Result<Entry> {
        let body = match self.body {
            None => None,
            Some(Kept::Row(stored)) => Some(bodies::decode(db, &self.header, stored)?),
            Some(Kept::Unpacked(packed)) => Some(packed),
        };
        Ok(Entry {
            header: self.header,
            body: body.map(Body),
        })
    }
}

/// The headers of the entries `query` returns, which a reader that skips
/// bodies, such as a replay, reads without decoding them. A packed entry's
/// header is in its block, which the read decompresses.
pub fn headers(db: &Connection, query: &Query) -> Result<Vec<Header>> {
    let found = found(db, query, Columns::Headers)?;
    Ok(found.into_iter().map(|found| found.header).collect())
}

/// The entries `query` returns, with their bodies decompressed.
pub fn entries(db: &Connection, query: &Query) -> Result<Vec<Entry>> {
    let found = found(db, query, Columns::Bodies)?;
    found.into_iter().map(|found| found.entry(db)).collect()
}

/// The entry `sequence`, in its row or its block, as a reference to it
/// reads it; none once it is gone.
pub fn entry(db: &Connection, sequence: Sequence) -> Result<Option<Entry>> {
    let row = (db.query_row(
        &format!("SELECT {HEADER_COLUMNS},body FROM log WHERE sequence=?1"),
        [sequence],
        found_row,
    ))
    .optional()?;
    if let Some(found) = row {
        return found.entry(db).map(Some);
    }
    for block in blocks::covering(db, sequence)? {
        let packed = block.unpack(db)?;
        if let Some(found) = block.found(packed).find(|f| f.header.sequence == sequence) {
            return found.entry(db).map(Some);
        }
    }
    Ok(None)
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
#[derive(Clone, Copy)]
pub(super) enum Columns {
    Headers,
    Bodies,
}

/// The entries `query` returns, from the rows and the blocks, the bodies
/// only when `columns` selects them. The blocks come in the order of their
/// first entries, so the read stops at the first block that starts after
/// the last entry its page keeps.
fn found(db: &Connection, query: &Query, columns: Columns) -> Result<Vec<Found>> {
    let page = Page::new(query, columns, rows(db, query, columns)?);
    page.fill(blocks::starts(db, query)?, |start| {
        let block = blocks::load(db, start.id)?;
        Ok(block.found(block.unpack(db)?).collect())
    })
}

/// The first entries of a read, in sequence order, as it gathers them from
/// rows and blocks.
pub(super) struct Page {
    after: Sequence,
    limit: usize,
    columns: Columns,
    entries: Vec<Found>,
}

impl Page {
    /// A page of `query`'s entries, which starts with `rows`, the first
    /// entries rows keep.
    pub(super) fn new(query: &Query, columns: Columns, rows: Vec<Found>) -> Self {
        Self {
            after: query.after,
            limit: query.limit as usize,
            columns,
            entries: rows,
        }
    }

    /// The page's entries once it takes those of the blocks that start at
    /// `starts`, in their order, each of which `load` reads. It stops at
    /// the first block that starts after its last entry.
    pub(super) fn fill(
        mut self,
        starts: Vec<blocks::Start>,
        mut load: impl FnMut(&blocks::Start) -> Result<Vec<Found>>,
    ) -> Result<Vec<Found>> {
        for start in starts {
            if self.ends_before(start.first) {
                break;
            }
            self.add(load(&start)?.into_iter());
        }
        Ok(self.entries)
    }

    /// Whether the page is full of entries before `first`, so that no
    /// entry from there on joins it.
    fn ends_before(&self, first: Sequence) -> bool {
        self.entries.len() >= self.limit
            && (self.entries.last()).is_none_or(|last| last.header.sequence < first)
    }

    /// Take those of `found` that come after the read's cursor, keeping the
    /// first entries up to the limit.
    fn add(&mut self, found: impl Iterator<Item = Found>) {
        let after = found.filter(|found| found.header.sequence > self.after);
        self.entries.extend(after.map(|found| match self.columns {
            Columns::Headers => Found {
                body: None,
                ..found
            },
            Columns::Bodies => found,
        }));
        self.entries.sort_by_key(|found| found.header.sequence);
        self.entries.truncate(self.limit);
    }
}

/// The first entries `query` returns of those rows keep.
fn rows(db: &Connection, query: &Query, columns: Columns) -> Result<Vec<Found>> {
    let mut statement = db.prepare_cached(&select_sql(query, columns))?;
    let rows = statement.query_map(
        params![query.after, query.space, query.class, query.limit],
        found_row,
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The SQL of [`rows`], which binds `query`'s fields in their order.
pub(super) fn select_sql(query: &Query, columns: Columns) -> String {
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
        "SELECT {HEADER_COLUMNS},{body} FROM log
            WHERE {space} AND {class} AND sequence>?1
            ORDER BY sequence LIMIT ?4"
    )
}

/// The columns of a row's header, which [`header`] reads, in its order.
pub(super) const HEADER_COLUMNS: &str =
    "sequence,at,class,kind,key,space,thread,dictionary,compressed";

/// A row of [`HEADER_COLUMNS`] then its body.
pub(super) fn found_row(row: &Row<'_>) -> rusqlite::Result<Found> {
    Ok(Found {
        header: header(row)?,
        body: row.get::<_, Option<Vec<u8>>>(9)?.map(Kept::Row),
    })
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
        block: None,
    })
}

#[cfg(test)]
mod tests;
