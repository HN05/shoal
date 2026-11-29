//! The pins of stored records: each JSON column's golden files and
//! migration sample in the store's `tests/fixtures/records`, named
//! `<table>.<column>`, and the columns the schema marks as JSON.
use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use schemars::JsonSchema;
use shoal_core::test_support::pins::pin_in;

use crate::records::StoredRecord;

/// The SQL function whose `CHECK` marks a column as JSON.
const MARK: &str = "json_valid";

/// A table's column, as `(table, column)`.
pub type Column = (String, String);

/// Pin the record `R`'s schema and `samples` for each of its columns, which
/// the schema must mark.
pub fn pin<R: StoredRecord>(samples: &[R::Value]) -> Result<()>
where
    R::Value: JsonSchema,
{
    let dir = records_dir()?;
    let marked = marked_columns()?;
    for &(table, column) in R::COLUMNS {
        ensure!(
            marked.contains(&(table.to_owned(), column.to_owned())),
            "the schema does not mark {table}.{column} as JSON: give the column \
             CHECK ({MARK}({column}))"
        );
        pin_in(&dir, &format!("{table}.{column}"), samples)?;
    }
    Ok(())
}

/// The store's `tests/fixtures/records`, found from the testing package's
/// directory, which lies in the store's workspace.
pub fn records_dir() -> Result<PathBuf> {
    // Read at run time: a test binary a workspace keeps from its seed build
    // was compiled in the seed's checkout.
    let package = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
    let store = (PathBuf::from(package).ancestors())
        .map(|dir| dir.join("crates/shoal-store"))
        .find(|store| store.join("Cargo.toml").is_file())
        .context("no crates/shoal-store above the testing package")?;
    Ok(store.join("tests/fixtures/records"))
}

/// Each column the schema marks as JSON with a `CHECK` on the column alone.
pub fn marked_columns() -> Result<BTreeSet<Column>> {
    let mut db = Connection::open_in_memory()?;
    crate::migrations::migrate(&mut db)?;
    let mut statement = db.prepare("SELECT name,sql FROM sqlite_schema WHERE type='table'")?;
    let tables = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut marked = BTreeSet::new();
    for table in tables {
        let (table, sql): (String, String) = table?;
        let mark = format!("{MARK}(");
        let marks = sql.split(&mark).skip(1);
        let columns = marks.filter_map(|after| Some(after.split_once(')')?.0.trim()));
        marked.extend(columns.map(|column| (table.clone(), column.to_owned())));
    }
    Ok(marked)
}
