//! The pins of stored records: each JSON column's golden files and
//! migration sample in its schema's `tests/fixtures/records`, named
//! `<table>.<column>`, and the columns the schema marks as JSON.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use schemars::JsonSchema;
use shoal_protocol::test_support::pins::pin_in;

use super::schemas::{checked, created, owned, package_dir};
use crate::kinds::Kind;
use crate::log::EntryClass;
use crate::records::StoredRecord;
use crate::schema::{LOG, Schema};

/// The SQL function whose `CHECK` marks a column as JSON.
const MARK: &str = "json_valid";

/// What the records directory names a record kind's files after, in
/// place of a column, as `<kind>.kind`.
pub(crate) const KIND: &str = "kind";

/// What the records directory holds of a column.
const SCHEMA_FILE: &str = ".schema.json";
pub(crate) const SAMPLES_FILE: &str = ".samples.json";
pub(crate) const MIGRATION_SAMPLE: &str = ".sql";

/// A table's column, as `(table, column)`.
pub type Column = (String, String);

/// Pin the record `R`'s schema and `samples` for each of its columns, which
/// the tables of `schema` hold and mark.
pub fn pin<R: StoredRecord>(schema: &'static Schema, samples: &[R::Value]) -> Result<()>
where
    R::Value: JsonSchema,
{
    let dir = records_dir(schema)?;
    let marked = marked_columns(schema)?;
    for &(table, column) in R::COLUMNS {
        if table == LOG {
            ensure!(
                is_log_class(column),
                "the change log has no class {column} to keep a record in"
            );
            pin_in(&dir, &format!("{table}.{column}"), samples)?;
            continue;
        }
        ensure!(
            marked.contains(&(table.to_owned(), column.to_owned())),
            "the {} schema does not mark {table}.{column} as JSON: give the column \
             CHECK ({MARK}({column})), or declare the record with the schema that \
             holds its table",
            schema.name
        );
        pin_in(&dir, &format!("{table}.{column}"), samples)?;
    }
    Ok(())
}

/// Whether `column` names a class of the change log's entries, which a
/// record of the log names as its column.
fn is_log_class(column: &str) -> bool {
    serde_json::from_value::<EntryClass>(column.into()).is_ok()
}

/// Pin the record kind `K`'s schema and `samples`, which its schema must
/// list among its kinds.
pub fn pin_kind<K: Kind>(samples: &[K::Record]) -> Result<()>
where
    K::Record: JsonSchema,
{
    let schema = K::schema();
    ensure!(
        schema.kinds.iter().any(|info| info.name() == K::NAME),
        "the {} schema does not list the kind {}: add it to the schema's kinds",
        schema.name,
        K::NAME
    );
    pin_in(
        &records_dir(schema)?,
        &format!("{}.{KIND}", K::NAME),
        samples,
    )
}

/// The `tests/fixtures/records` of the package that declares `schema`.
pub fn records_dir(schema: &Schema) -> Result<PathBuf> {
    Ok(package_dir(schema)?.join("tests/fixtures/records"))
}

/// Each column of a table of `schema` that it marks as JSON with a `CHECK`
/// on the column alone.
pub fn marked_columns(schema: &'static Schema) -> Result<BTreeSet<Column>> {
    let db = created(&checked(schema))?;
    let owned = owned(schema)?;
    let mut statement = db.prepare("SELECT name,sql FROM sqlite_schema WHERE type='table'")?;
    let tables = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut marked = BTreeSet::new();
    for table in tables {
        let (table, sql): (String, String) = table?;
        if !owned.contains(&table) {
            continue;
        }
        let mark = format!("{MARK}(");
        let marks = sql.split(&mark).skip(1);
        let columns = marks.filter_map(|after| Some(after.split_once(')')?.0.trim()));
        marked.extend(columns.map(|column| (table.clone(), column.to_owned())));
    }
    Ok(marked)
}

/// The columns whose file in `dir` ends in `suffix`: none before the first
/// pin.
pub(crate) fn columns_with(dir: &Path, suffix: &str) -> Result<BTreeSet<Column>> {
    let mut columns = BTreeSet::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(columns),
        Err(error) => return Err(error).with_context(|| format!("read {}", dir.display())),
    };
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let Some(column) = name.strip_suffix(suffix) else {
            continue;
        };
        let (table, column) = column
            .split_once('.')
            .with_context(|| format!("{name} names no table.column"))?;
        if column == KIND {
            continue;
        }
        columns.insert((table.to_owned(), column.to_owned()));
    }
    Ok(columns)
}

/// The kinds whose file in `dir` ends in `suffix`.
pub(crate) fn kinds_with(dir: &Path, suffix: &str) -> Result<BTreeSet<String>> {
    let kind_suffix = format!(".{KIND}{suffix}");
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error).with_context(|| format!("read {}", dir.display())),
    };
    let mut kinds = BTreeSet::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(kind) = name.strip_suffix(&kind_suffix) {
            kinds.insert(kind.to_owned());
        }
    }
    Ok(kinds)
}

fn named(columns: impl IntoIterator<Item = Column>) -> String {
    let names: Vec<_> = (columns.into_iter())
        .map(|(table, column)| format!("{table}.{column}"))
        .collect();
    names.join(", ")
}

/// Check that the columns `schema` marks, those pinned in its records
/// directory and those with a migration sample there are one set.
pub fn check_columns(schema: &'static Schema) -> Result<()> {
    let dir = records_dir(schema)?;
    let pinned = columns_with(&dir, SAMPLES_FILE)?;
    let mut marked = marked_columns(schema)?;
    // The log's bodies are no JSON column: a record of the log is marked
    // by its pin.
    marked.extend(
        (pinned.iter())
            .filter(|(table, column)| table == LOG && is_log_class(column))
            .cloned(),
    );
    let schemas = columns_with(&dir, SCHEMA_FILE)?;
    let sampled = columns_with(&dir, MIGRATION_SAMPLE)?;
    let problems = [
        (
            "marked as JSON but not pinned",
            marked.difference(&pinned).cloned().collect::<Vec<_>>(),
        ),
        (
            "pinned but not marked as JSON",
            pinned.difference(&marked).cloned().collect(),
        ),
        (
            "given samples but no schema",
            pinned.symmetric_difference(&schemas).cloned().collect(),
        ),
        (
            "pinned without a migration sample",
            pinned.difference(&sampled).cloned().collect(),
        ),
        (
            "given a migration sample but not pinned",
            sampled.difference(&pinned).cloned().collect(),
        ),
    ];
    let mut found: Vec<_> = (problems.into_iter())
        .filter(|(_, columns)| !columns.is_empty())
        .map(|(problem, columns)| format!("{problem}: {}", named(columns)))
        .collect();
    found.extend(kind_problems(schema, &dir)?);
    ensure!(
        found.is_empty(),
        "columns and kinds of {}:\n{}",
        dir.display(),
        found.join("\n")
    );
    Ok(())
}

/// What keeps the kinds `schema` lists, those pinned in `dir` and those
/// with a migration sample there from being one set.
fn kind_problems(schema: &Schema, dir: &Path) -> Result<Vec<String>> {
    let listed = (schema.kinds.iter())
        .map(|info| info.name().to_owned())
        .collect();
    let kinds = KindFiles {
        listed,
        pinned: kinds_with(dir, SAMPLES_FILE)?,
        schemas: kinds_with(dir, SCHEMA_FILE)?,
        sampled: kinds_with(dir, MIGRATION_SAMPLE)?,
    };
    Ok(kinds.problems())
}

/// The kinds a schema lists, and those with each file of the records
/// directory.
struct KindFiles {
    listed: BTreeSet<String>,
    pinned: BTreeSet<String>,
    schemas: BTreeSet<String>,
    sampled: BTreeSet<String>,
}

impl KindFiles {
    /// What keeps these sets from being one, a line for each problem.
    fn problems(&self) -> Vec<String> {
        let Self {
            listed,
            pinned,
            schemas,
            sampled,
        } = self;
        let problems = [
            (
                "listed but not pinned",
                listed.difference(pinned).cloned().collect::<Vec<_>>(),
            ),
            (
                "pinned but not listed",
                pinned.difference(listed).cloned().collect(),
            ),
            (
                "given samples but no schema",
                pinned.symmetric_difference(schemas).cloned().collect(),
            ),
            (
                "pinned without a migration sample",
                pinned.difference(sampled).cloned().collect(),
            ),
            (
                "given a migration sample but not pinned",
                sampled.difference(pinned).cloned().collect(),
            ),
        ];
        (problems.into_iter())
            .filter(|(_, kinds)| !kinds.is_empty())
            .map(|(problem, kinds)| format!("kinds {problem}: {}", kinds.join(", ")))
            .collect()
    }
}

#[cfg(test)]
mod tests;
