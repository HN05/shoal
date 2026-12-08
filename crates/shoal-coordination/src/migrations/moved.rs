//! What the migrations that move tables into the store's records share:
//! reading a row's columns and record into the JSON of its record, in the
//! shape the kind had at that migration, which later changes to the
//! kind's type leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

/// A record to append, as its fields so far.
pub(super) type Fields = Map<String, Value>;

/// Append a record of `kind` for each row `sql` selects, as `build` makes
/// it: its key, its space and its fields.
pub(super) fn each(
    db: &Connection,
    kind: &str,
    sql: &str,
    build: impl Fn(&Row<'_>) -> Result<(Key, Option<SpaceId>, Fields)>,
) -> Result<()> {
    let mut statement = db.prepare(sql)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (key, space, fields) = build(row)?;
        put_moved(db, kind, &key, space.as_ref(), &fields)?;
    }
    Ok(())
}

/// The fields of the JSON object column `at` of `row` holds, none when
/// it holds NULL.
pub(super) fn record(row: &Row<'_>, at: usize) -> Result<Fields> {
    let Some(text) = row.get::<_, Option<String>>(at)? else {
        return Ok(Fields::new());
    };
    match serde_json::from_str(&text)? {
        Value::Object(object) => Ok(object),
        _ => bail!("a record that is no JSON object"),
    }
}

/// The JSON of column `at` of `row`, as SQLite holds it: an integer, a
/// real or text, or none for NULL.
pub(super) fn column(row: &Row<'_>, at: usize) -> Result<Option<Value>> {
    use rusqlite::types::ValueRef;
    Ok(match row.get_ref(at)? {
        ValueRef::Null => None,
        ValueRef::Integer(value) => Some(Value::from(value)),
        ValueRef::Real(value) => Some(Value::from(value)),
        ValueRef::Text(text) => Some(Value::from(std::str::from_utf8(text)?)),
        ValueRef::Blob(_) => bail!("a column that holds a blob"),
    })
}

/// Set `name` of `fields` to column `at` of `row`, leaving it out for
/// NULL.
pub(super) fn put(fields: &mut Fields, name: &str, row: &Row<'_>, at: usize) -> Result<()> {
    if let Some(value) = column(row, at)? {
        fields.insert(name.to_owned(), value);
    }
    Ok(())
}
