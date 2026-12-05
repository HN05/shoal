//! The check that the stored records' pins prove the migrations: each
//! pinned column's migration sample holds rows in the shape the column had
//! at the floor, or at the migration that created its table, and the
//! migrations after it must turn them into the column's golden samples.
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use serde_json::Value;

use super::{at_floor, checked};
use crate::schema::migrate::{migrate_registered, migrate_until};
use crate::schema::{LOG, Schema};
use crate::state::load::{self, Unknown};
use crate::test_support::records::{
    Column, KIND, MIGRATION_SAMPLE, SAMPLES_FILE, columns_with, kinds_with, records_dir,
};

/// What begins the line of a migration sample after which its rows wait
/// for a later migration, whose schema and version follow, as
/// `-- At core migration 356`.
const LATER: &str = "-- At ";

/// The line of a migration sample after which its rows go into a database
/// of their own, as the rows of a table that holds one row must.
const ANOTHER_DATABASE: &str = "-- In another database:";

/// Check that each migration sample of a column of `schema` migrates into
/// the column's golden samples.
pub fn check(schema: &'static Schema) -> Result<()> {
    let schemas = checked(schema);
    let dir = records_dir(schema)?;
    let mut failures = Vec::new();
    for kind in kinds_with(&dir, MIGRATION_SAMPLE)? {
        if let Err(error) = migrated_kind_sample(&schemas, &dir, &kind) {
            failures.push(format!("kind {kind}: {error:#}"));
        }
    }
    let columns = columns_with(&dir, MIGRATION_SAMPLE)?;
    failures.extend(std::thread::scope(|scope| {
        let checks: Vec<_> = (columns.iter())
            .map(|column| {
                (
                    column,
                    scope.spawn(|| migrated_sample(&schemas, &dir, column)),
                )
            })
            .collect();
        (checks.into_iter())
            .filter_map(|((table, column), check)| match check.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(format!("{table}.{column}: {error:#}")),
                Err(_) => Some(format!("{table}.{column}: the check panicked")),
            })
            .collect::<Vec<String>>()
    }));
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n\n"));
    Ok(())
}

/// Check that the migration sample of `column` in `dir` migrates into its
/// golden samples through `schemas`.
fn migrated_sample(schemas: &[&Schema], dir: &Path, (table, column): &Column) -> Result<()> {
    let name = format!("{table}.{column}");
    let sample = std::fs::read_to_string(dir.join(format!("{name}{MIGRATION_SAMPLE}")))?;
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(
        dir.join(format!("{name}{SAMPLES_FILE}")),
    )?)?;
    let mut migrated = Vec::new();
    for database in sample.split(&format!("{ANOTHER_DATABASE}\n")) {
        migrated.extend(migrated_rows(schemas, table, column, database)?);
    }
    matches_golden(migrated, &golden)
}

/// Refuse `migrated` unless it holds the `golden` samples, no more and no
/// fewer.
fn matches_golden(migrated: Vec<Value>, golden: &Value) -> Result<()> {
    let migrated = sorted(migrated);
    let golden = sorted(golden.as_array().cloned().unwrap_or_default());
    let unmatched: Vec<_> = migrated
        .iter()
        .filter(|row| !golden.contains(row))
        .collect();
    let missing: Vec<_> = golden
        .iter()
        .filter(|sample| !migrated.contains(sample))
        .collect();
    if !unmatched.is_empty() || !missing.is_empty() {
        bail!(
            "the migrated rows differ from the golden samples: a shape change needs a \
             migration that rewrites the old rows, and a new sample a row in the migration \
             sample\nmigrated rows no golden sample matches:\n{}\ngolden samples no row \
             migrated into:\n{}",
            lines(&unmatched),
            lines(&missing)
        );
    }
    Ok(())
}

/// Check that the migration sample of the record kind `kind` in `dir`,
/// rows in the shape of the tables it came from at the floor, migrates
/// through `schemas` and an upgrade of the records into its golden
/// samples.
fn migrated_kind_sample(schemas: &[&Schema], dir: &Path, kind: &str) -> Result<()> {
    let name = format!("{kind}.{KIND}");
    let sample = std::fs::read_to_string(dir.join(format!("{name}{MIGRATION_SAMPLE}")))?;
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(
        dir.join(format!("{name}{SAMPLES_FILE}")),
    )?)?;
    let mut migrated = Vec::new();
    for database in sample.split(&format!("{ANOTHER_DATABASE}\n")) {
        let mut db = quiet_floor()?;
        for (later, rows) in stages(database)? {
            if let Some((schema, version)) = later {
                reach(&mut db, schemas, &schema, version)?;
            }
            (db.execute_batch(&rows)).context("insert the migration sample")?;
        }
        migrate_registered(&mut db, schemas)?;
        migrated.extend(kind_values(&db, schemas, kind)?);
    }
    matches_golden(migrated, &golden)
}

/// The JSON of each record of `kind` that `db` keeps, once an upgrade to
/// `schemas` migrated them.
fn kind_values(db: &Connection, schemas: &[&Schema], kind: &str) -> Result<Vec<Value>> {
    let kinds: Vec<_> = (schemas.iter())
        .flat_map(|schema| schema.kinds.iter().copied())
        .collect();
    let mut kept = load::kept(db)?;
    crate::schema::records::migrate(&mut kept, &kinds)?;
    let state = load::decoded(kept, &kinds, Unknown::Refuse)?;
    let Some(records) = state.kind(kind) else {
        return Ok(Vec::new());
    };
    (records.iter())
        .map(|(_, record)| records.info.json(record))
        .collect()
}

/// The values of `column` in `table` once the rows of the migration
/// sample `rows`, which one database holds, are migrated through `schemas`.
fn migrated_rows(schemas: &[&Schema], table: &str, column: &str, rows: &str) -> Result<Vec<Value>> {
    let mut db = holding(schemas, table)?;
    for (later, rows) in stages(rows)? {
        let at = match later {
            Some((schema, version)) => {
                reach(&mut db, schemas, &schema, version)?;
                format!("{schema} migration {version}")
            }
            None => "the first version that has the table".to_owned(),
        };
        (db.execute_batch(&rows))
            .with_context(|| format!("insert the migration sample at {at}"))?;
    }
    migrate_registered(&mut db, schemas)?;
    column_values(&db, table, column)
}

/// A migration, as its schema's name and its version.
type At = (String, i64);

/// The rows of a migration `sample`, each with the later migration it
/// waits for: a line [`LATER`], a schema and a version begins rows of a
/// shape that migration first allowed.
fn stages(sample: &str) -> Result<Vec<(Option<At>, String)>> {
    let mut stages = vec![(None, String::new())];
    for line in sample.lines() {
        if let Some(later) = line.strip_prefix(LATER) {
            stages.push((Some(later_migration(later)?), String::new()));
        } else {
            let rows = &mut stages.last_mut().expect("a first stage").1;
            rows.push_str(line);
            rows.push('\n');
        }
    }
    Ok(stages)
}

/// The schema and version that `later`, a [`LATER`] line after its start,
/// names.
fn later_migration(later: &str) -> Result<At> {
    let named = || format!("{LATER}{later} names no schema's migration");
    let (schema, version) = later.split_once(" migration ").with_context(named)?;
    let digits = version.split(|c: char| !c.is_ascii_digit()).next();
    let version = digits.unwrap_or_default().parse().with_context(named)?;
    Ok((schema.to_owned(), version))
}

/// Bring `db` to `version` of the schema `name`, each of `schemas` before
/// it to its end.
pub(super) fn reach(
    db: &mut Connection,
    schemas: &[&Schema],
    name: &str,
    version: i64,
) -> Result<()> {
    let Some(position) = schemas.iter().position(|schema| schema.name == name) else {
        bail!("no schema {name} migrates here");
    };
    for before in &schemas[..position] {
        migrate_until(db, before, before.version)?;
    }
    migrate_until(db, schemas[position], version)
}

/// A database at the first version that has `table`: the floor, or the
/// migration of `schemas` that created it. Its triggers journal nothing,
/// so the sample's rows are all its columns hold. A record of the change
/// log starts at the floor, where its sample's rows go into the table that
/// kept the record before the log.
fn holding(schemas: &[&Schema], table: &str) -> Result<Connection> {
    let mut db = quiet_floor()?;
    if table == LOG {
        return Ok(db);
    }
    let mut steps = (schemas.iter()).flat_map(|schema| {
        schema
            .migrations
            .iter()
            .map(move |(version, ..)| (schema, *version))
    });
    while !crate::exists(
        &db,
        "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
        [table],
    )? {
        let Some((schema, version)) = steps.next() else {
            bail!("no migration creates the table {table}");
        };
        reach(&mut db, schemas, schema.name, version)?;
    }
    Ok(db)
}

/// A database of the floor whose triggers journal nothing, so the rows a
/// test inserts are all its tables hold.
pub fn quiet_floor() -> Result<Connection> {
    let db = at_floor()?;
    let ignore = FunctionFlags::SQLITE_UTF8;
    db.create_scalar_function("journal_append", 3, ignore, |_| Ok(rusqlite::types::Null))?;
    db.create_scalar_function("journal_amend_created_base", 2, ignore, |_| {
        Ok(rusqlite::types::Null)
    })?;
    Ok(db)
}

/// The JSON of each row's `column` that holds a value, or of each body of
/// the change log's class `column` names.
fn column_values(db: &Connection, table: &str, column: &str) -> Result<Vec<Value>> {
    if table == LOG {
        return log_bodies(db, column);
    }
    let mut statement = db.prepare(&format!(
        "SELECT \"{column}\" FROM \"{table}\" WHERE \"{column}\" IS NOT NULL"
    ))?;
    let texts = statement.query_map([], |row| row.get::<_, String>(0))?;
    texts
        .map(|text| Ok(serde_json::from_str(&text?)?))
        .collect()
}

/// The body of each entry of the change log's class `class` as JSON.
fn log_bodies(db: &Connection, class: &str) -> Result<Vec<Value>> {
    let class: crate::log::EntryClass = serde_json::from_value(class.into())?;
    let all = crate::log::Query {
        class: Some(class),
        ..crate::log::Query::after(crate::log::Sequence::START, u32::MAX)
    };
    (crate::log::entries(db, &all)?.into_iter())
        .filter_map(|entry| entry.body)
        .map(|body| body.json())
        .collect()
}

fn sorted(mut values: Vec<Value>) -> Vec<Value> {
    values.sort_by_cached_key(Value::to_string);
    values
}

fn lines(values: &[&Value]) -> String {
    match values {
        [] => "  none".to_owned(),
        values => (values.iter())
            .map(|value| format!("  {value}"))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}
