//! The Rust of the migrations that move the agents schema's tables into
//! the store's records. Each builds a record as JSON in the shape its kind
//! had at that migration, which later changes to the kind's type leave
//! alone.
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, Row, types::ValueRef};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kinds::put_moved};

pub(super) mod entries;
pub(super) mod executions;
pub(super) mod machine;
pub(super) mod operations;
pub(super) mod queue;
pub(super) mod saved;
pub(super) mod spaces;
pub(super) mod turns;
pub(super) mod waits;

/// A table whose rows become records of a kind.
struct Moved {
    kind: &'static str,
    /// The query of its rows. A column named `record` holds a JSON object,
    /// whose fields the record takes, and one named `record_<field>` the
    /// JSON of that field. Every other column becomes the field of its name,
    /// unless it is null.
    rows: &'static str,
    /// The key of a record.
    key: fn(&Map<String, Value>) -> Result<Key>,
    /// The field that names the space a record belongs to.
    space: Option<&'static str>,
}

impl Moved {
    /// Append a record for each row, before the table goes.
    fn run(&self, db: &Connection) -> Result<()> {
        let mut statement = db.prepare(self.rows)?;
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let record = fields(row, &columns)?;
            let key = (self.key)(&record)?;
            let space = match self.space {
                Some(field) => Some(SpaceId::from(text(&record, field)?.to_owned())),
                None => None,
            };
            put_moved(db, self.kind, &key, space.as_ref(), &record)
                .with_context(|| format!("move {} {key}", self.kind))?;
        }
        Ok(())
    }
}

/// The fields of the record `row` holds, whose columns are `columns`.
fn fields(row: &Row<'_>, columns: &[String]) -> Result<Map<String, Value>> {
    let mut record = Map::new();
    for (at, column) in columns.iter().enumerate() {
        if column == "record" {
            record.extend(object(row, at)?);
            continue;
        }
        if let Some(field) = column.strip_prefix("record_") {
            if let Some(text) = row.get::<_, Option<String>>(at)? {
                record.insert(field.to_owned(), serde_json::from_str(&text)?);
            }
            continue;
        }
        let value = match row.get_ref(at)? {
            ValueRef::Null => continue,
            ValueRef::Integer(number) => Value::from(number),
            ValueRef::Real(number) => Value::from(number),
            ValueRef::Text(text) => Value::from(std::str::from_utf8(text)?),
            ValueRef::Blob(_) => bail!("column {column} holds a blob"),
        };
        record.insert(column.clone(), value);
    }
    Ok(record)
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}

/// The text of the field `name` of `record`.
fn text<'r>(record: &'r Map<String, Value>, name: &str) -> Result<&'r str> {
    (record.get(name).and_then(Value::as_str)).with_context(|| format!("a record without {name}"))
}

/// The key of a record keyed on its space alone.
fn by_space(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::new(text(record, "space_id")?))
}
