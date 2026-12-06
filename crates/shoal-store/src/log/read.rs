//! Reads of the log's entries in sequence order, from the rows of its tail
//! and the blocks of its older history alike.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter, types::Value};

use super::{Body, Entry, EntryClass, Header, Order, Query, Sequence, blocks, bodies};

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

/// The entries `sequences` names, in sequence order, as references to them
/// read them, unpacking each block they share once. A sequence number that
/// names no entry is skipped.
pub fn entries_at(db: &Connection, sequences: &[Sequence]) -> Result<Vec<Entry>> {
    let wanted: BTreeSet<Sequence> = sequences.iter().copied().collect();
    let mut found = rows_at(db, &wanted)?;
    let packed: BTreeSet<Sequence> = (wanted.into_iter())
        .filter(|sequence| !found.contains_key(sequence))
        .collect();
    found.extend(packed_at(db, &packed)?);
    found.into_values().map(|found| found.entry(db)).collect()
}

/// The entries of `wanted` that the log's rows hold, by sequence number.
fn rows_at(db: &Connection, wanted: &BTreeSet<Sequence>) -> Result<BTreeMap<Sequence, Found>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {HEADER_COLUMNS},body FROM log
            WHERE sequence IN (SELECT value FROM json_each(?1))"
    ))?;
    let numbers: Vec<i64> = wanted.iter().map(|sequence| sequence.get()).collect();
    let rows = statement.query_map([serde_json::to_string(&numbers)?], found_row)?;
    let mut found = BTreeMap::new();
    for row in rows {
        let row = row?;
        found.insert(row.header.sequence, row);
    }
    Ok(found)
}

/// The entries of `wanted` that the blocks hold, by sequence number,
/// unpacking each block they share once.
fn packed_at(db: &Connection, wanted: &BTreeSet<Sequence>) -> Result<BTreeMap<Sequence, Found>> {
    let (mut found, mut unpacked) = (BTreeMap::new(), BTreeSet::new());
    for &sequence in wanted {
        if found.contains_key(&sequence) {
            continue;
        }
        for block in blocks::covering(db, sequence)? {
            if !unpacked.insert(block.id) {
                continue;
            }
            let held = block.unpack(db)?;
            let held = block
                .found(held)
                .filter(|f| wanted.contains(&f.header.sequence));
            found.extend(held.map(|f| (f.header.sequence, f)));
        }
    }
    Ok(found)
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

/// The sequence number of the oldest entry of `class` the log keeps, in a
/// row or a block, whose range starts at its first entry; none when it
/// keeps none.
pub fn first_sequence(db: &Connection, class: EntryClass) -> Result<Option<Sequence>> {
    Ok(db.query_row(
        "SELECT MIN(first) FROM (
            SELECT MIN(sequence) AS first FROM log WHERE class=?1
            UNION ALL SELECT MIN(first_sequence) FROM log_blocks WHERE class=?1)",
        [class],
        |row| row.get(0),
    )?)
}

/// Which columns a read selects.
#[derive(Clone, Copy)]
pub(super) enum Columns {
    Headers,
    Bodies,
}

/// The entries `query` returns, from the rows and the blocks, the bodies
/// only when `columns` selects them. The blocks come in the order of their
/// entries, so the read stops at the first block whose entries all come
/// after the last its page keeps.
fn found(db: &Connection, query: &Query, columns: Columns) -> Result<Vec<Found>> {
    let page = Page::new(query, columns, rows(db, query, columns)?);
    page.fill(blocks::starts(db, query)?, |start| {
        let block = blocks::load(db, start.id)?;
        Ok(block.found(block.unpack(db)?).collect())
    })
}

/// The first entries of a read, in its order, as it gathers them from rows
/// and blocks.
pub(super) struct Page {
    query: Query,
    limit: usize,
    columns: Columns,
    entries: Vec<Found>,
}

impl Page {
    /// A page of `query`'s entries, which starts with `rows`, the first
    /// entries rows keep.
    pub(super) fn new(query: &Query, columns: Columns, rows: Vec<Found>) -> Self {
        Self {
            query: query.clone(),
            limit: query.limit as usize,
            columns,
            entries: rows,
        }
    }

    /// The page's entries once it takes those of the blocks that start at
    /// `starts`, in their order, each of which `load` reads. It stops at
    /// the first block whose entries all come after its last.
    pub(super) fn fill(
        mut self,
        starts: Vec<blocks::Start>,
        mut load: impl FnMut(&blocks::Start) -> Result<Vec<Found>>,
    ) -> Result<Vec<Found>> {
        for start in starts {
            if self.ends_before(start.nearest) {
                break;
            }
            self.add(load(&start)?.into_iter());
        }
        Ok(self.entries)
    }

    /// Whether the page is full of entries that come before `nearest` in
    /// its order, so that no entry from there on joins it.
    fn ends_before(&self, nearest: Sequence) -> bool {
        self.entries.len() >= self.limit
            && (self.entries.last()).is_none_or(|last| match self.query.order {
                Order::OldestFirst => last.header.sequence < nearest,
                Order::NewestFirst => last.header.sequence > nearest,
            })
    }

    /// Take those of `found` that the read returns, keeping the first
    /// entries in its order up to the limit.
    fn add(&mut self, found: impl Iterator<Item = Found>) {
        let admitted = found.filter(|found| self.query.admits(&found.header));
        let admitted: Vec<_> = admitted
            .map(|found| match self.columns {
                Columns::Headers => Found {
                    body: None,
                    ..found
                },
                Columns::Bodies => found,
            })
            .collect();
        self.entries.extend(admitted);
        match self.query.order {
            Order::OldestFirst => self.entries.sort_by_key(|found| found.header.sequence),
            Order::NewestFirst => {
                (self.entries).sort_by_key(|found| std::cmp::Reverse(found.header.sequence))
            }
        }
        self.entries.truncate(self.limit);
    }
}

/// The first entries `query` returns of those rows keep.
fn rows(db: &Connection, query: &Query, columns: Columns) -> Result<Vec<Found>> {
    let (sql, values) = select_sql(query, columns);
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map(params_from_iter(values), found_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The SQL of [`rows`], with the values it binds.
pub(super) fn select_sql(query: &Query, columns: Columns) -> (String, Vec<Value>) {
    let body = match columns {
        Columns::Headers => "NULL",
        Columns::Bodies => "body",
    };
    let mut filter = Filter::default();
    filter.add("sequence>?", query.after.get());
    if let Some(before) = query.before {
        filter.add("sequence<?", before.get());
    }
    filter.matching(
        query,
        "space=?",
        "class=?",
        "kind IN (SELECT value FROM json_each(?))",
    );
    if let Some(since) = query.since {
        filter.add("at>=?", since.seconds());
    }
    if let Some(until) = query.until {
        filter.add("at<?", until.seconds());
    }
    let order = match query.order {
        Order::OldestFirst => "sequence",
        Order::NewestFirst => "sequence DESC",
    };
    filter.values.push(Value::Integer(query.limit.into()));
    let sql = format!(
        "SELECT {HEADER_COLUMNS},{body} FROM log WHERE {} ORDER BY {order} LIMIT ?",
        filter.conditions.join(" AND ")
    );
    (sql, filter.values)
}

/// The conditions of a read's SQL, each with the value it binds.
#[derive(Default)]
pub(super) struct Filter {
    pub conditions: Vec<String>,
    pub values: Vec<Value>,
}

impl Filter {
    /// Add `condition`, which binds `value` at its one `?`.
    pub(super) fn add(&mut self, condition: &str, value: impl Into<Value>) {
        self.conditions.push(condition.to_owned());
        self.values.push(value.into());
    }

    /// Add the conditions on the space, class and kinds `query` names,
    /// as `space`, `class` and `kinds` state them.
    pub(super) fn matching(&mut self, query: &Query, space: &str, class: &str, kinds: &str) {
        if let Some(id) = &query.space {
            self.add(space, id.as_str().to_owned());
        }
        if let Some(named) = query.class {
            self.add(class, named.as_str().to_owned());
        }
        if let Some(named) = &query.kinds {
            self.add(kinds, serde_json::Value::from(named.clone()).to_string());
        }
    }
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
