//! Reads of the log's entries in sequence order.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{Body, Entry, Header, Query, Sequence, bodies};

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
pub(super) enum Columns {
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
