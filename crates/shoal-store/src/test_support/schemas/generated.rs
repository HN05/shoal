//! The check that a schema's generated schema is what its migrations make,
//! which also writes it anew.
use std::collections::BTreeSet;

use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use rusqlite::types::Value;

use super::{at_floor, checked, created, objects, package_dir};
use crate::CORE;
use crate::schema::{Schema, migrate::migrate};

/// The variable that has [`check`] write the generated schema anew from the
/// migrations.
const WRITE_SCHEMA: &str = "SHOAL_WRITE_SCHEMA";

/// The table of each schema's version, which core's generated schema makes
/// empty: the store records the versions as it creates each schema.
const VERSIONS: &str = "schema_versions";

/// Check that a new database takes the schema the migrations of `schema`
/// make from the floor, and with [`WRITE_SCHEMA`] set, write its generated
/// schema anew first.
pub fn check(schema: &'static Schema) -> Result<()> {
    let last = schema.migrations.last().map(|(version, ..)| *version);
    ensure!(
        schema.version == last.unwrap_or(schema.floor.version()),
        "the {} schema's version is {}, not its last migration's",
        schema.name,
        schema.version
    );
    let schemas = checked(schema);
    let mut migrated = at_floor()?;
    migrate(&mut migrated, &schemas)?;
    if std::env::var_os(WRITE_SCHEMA).is_some() {
        write(schema, &migrated)?;
    }
    let created = created(&schemas)?;
    // Core's migrations still make the tables it handed over, which only
    // the schema that owns them now compares.
    let made = objects(&created)?;
    let compared = |table: &str| made.contains(table) || CORE.handed_over_to(table).is_none();
    ensure!(
        contents(&created, compared)? == contents(&migrated, compared)?,
        "the generated {} schema is not what its migrations make; write it anew with {}",
        schema.name,
        command(schema)
    );
    Ok(())
}

/// Check that a new database with `schemas`, which start with core, takes
/// all that their migrations make from the floor, the tables core handed
/// over included.
pub fn check_together(schemas: &[&'static Schema]) -> Result<()> {
    let mut migrated = at_floor()?;
    migrate(&mut migrated, schemas)?;
    let created = created(schemas)?;
    ensure!(
        contents(&created, |_| true)? == contents(&migrated, |_| true)?,
        "a new database with every schema differs from one their migrations make: \
         a table core handed over needs the schema that owns it"
    );
    Ok(())
}

/// The command that writes the generated schema of `schema` anew.
fn command(schema: &Schema) -> String {
    let package = schema.package.rsplit('/').next().unwrap_or(schema.package);
    format!("{WRITE_SCHEMA}=1 cargo nextest run -p {package} -E 'test(a_new_database_takes)'")
}

/// Write the generated schema of `schema` from `migrated`, which took the
/// migrations from the floor.
fn write(schema: &'static Schema, migrated: &Connection) -> Result<()> {
    let mut core_only = at_floor()?;
    migrate(&mut core_only, &[&CORE])?;
    let core: BTreeSet<_> = (objects(&core_only)?.into_iter())
        .filter(|table| CORE.handed_over_to(table).is_none())
        .collect();
    let is_core = schema.name == CORE.name;
    // Core's migrations make the tables of every schema it handed them to,
    // and `schema` owns only its own.
    let owns = |table: &str| match is_core {
        true => core.contains(table),
        false => {
            !core.contains(table)
                && CORE
                    .handed_over_to(table)
                    .is_none_or(|to| to == schema.name)
        }
    };
    let path = package_dir(schema)?.join("src/migrations/schema.sql");
    std::fs::write(&path, schema_of(schema, migrated, owns)?)
        .with_context(|| format!("write {}", path.display()))
}

/// The statements that made `db`'s schema objects of `kind` on the tables
/// `owns` accepts, in the order it made them.
fn statements(db: &Connection, kind: &str, owns: &dyn Fn(&str) -> bool) -> Result<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT tbl_name,sql FROM sqlite_schema WHERE type=?1 AND sql IS NOT NULL
            AND name NOT LIKE 'sqlite_%' ORDER BY rowid",
    )?;
    let rows = statement.query_map([kind], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let rows = rows.collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    Ok((rows.into_iter())
        .filter(|(table, _)| owns(table))
        .map(|(_, sql)| sql)
        .collect())
}

/// The names of `db`'s tables that `owns` accepts, SQLite's own included.
fn tables(db: &Connection, owns: &dyn Fn(&str) -> bool) -> Result<Vec<String>> {
    let mut statement =
        db.prepare("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY rowid")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    let names = rows.collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(names.into_iter().filter(|name| owns(name)).collect())
}

/// The rows of `table`, each as the SQL values that insert it.
pub fn rows(db: &Connection, table: &str) -> Result<Vec<String>> {
    let mut statement = db.prepare(&format!("SELECT * FROM \"{table}\""))?;
    let columns = statement.column_count();
    let rows = statement.query_map([], |row| {
        let values = (0..columns)
            .map(|column| row.get::<_, Value>(column).map(literal))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(format!("({})", values.join(", ")))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `value` as an SQL literal.
fn literal(value: Value) -> String {
    match value {
        Value::Null => "NULL".to_owned(),
        Value::Integer(number) => number.to_string(),
        Value::Real(number) => number.to_string(),
        Value::Text(text) => format!("'{}'", text.replace('\'', "''")),
        Value::Blob(bytes) => {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            format!("X'{hex}'")
        }
    }
}

/// The SQL that makes the objects of `db` on the tables `owns` accepts, with
/// the rows they hold: tables first, so that each index finds its table,
/// then the rows, before the triggers that inserting them would set off.
fn schema_of(schema: &Schema, db: &Connection, owns: impl Fn(&str) -> bool) -> Result<String> {
    let mut sql = statements(db, "table", &owns)?;
    sql.extend(statements(db, "index", &owns)?);
    sql.extend(statements(db, "view", &owns)?);
    let filled = tables(db, &owns)?
        .into_iter()
        .filter(|table| table != VERSIONS);
    for table in filled {
        let inserts = rows(db, &table)?.into_iter();
        sql.extend(inserts.map(|row| format!("INSERT INTO \"{table}\" VALUES {row}")));
    }
    sql.extend(statements(db, "trigger", &owns)?);
    Ok(format!(
        "-- The schema the migrations of the {} schema make, which a new database\n\
         -- takes. Written by\n\
         -- {}\n\n{};\n",
        schema.name,
        command(schema),
        sql.join(";\n\n")
    ))
}

/// Each schema object of `db` on the tables `compared` accepts, SQLite's
/// own included, with the statement that made it and a table's rows.
pub type Contents = Vec<(String, Option<String>, Vec<String>)>;

/// The [`Contents`] of `db` on the tables `compared` accepts.
pub fn contents(db: &Connection, compared: impl Fn(&str) -> bool) -> Result<Contents> {
    let mut statement = db.prepare(
        "SELECT type || ' ' || name, sql, type='table', name, tbl_name FROM sqlite_schema
            ORDER BY type, name",
    )?;
    let objects = statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, bool>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<(String, Option<String>, bool, String, String)>>>()?;
    let mut found = Vec::new();
    for (object, sql, table, name, on) in objects {
        if !compared(&on) {
            continue;
        }
        let rows = if table { rows(db, &name)? } else { Vec::new() };
        found.push((object, sql, rows));
    }
    Ok(found)
}
