//! The checks each schema's crate runs on its schema with
//! [`schema_tests!`](crate::schema_tests), and the databases they start
//! from.
use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;

use crate::CORE;
use crate::schema::{Schema, migrate::migrate};

pub mod generated;
pub mod samples;
#[cfg(feature = "test-support")]
pub mod writes;

/// The schema [`FLOOR_RELEASE`](crate::schema::FLOOR_RELEASE) wrote, which
/// every migration starts from.
const FLOOR_SCHEMA: &str = include_str!("../../tests/fixtures/schema_v0.21.0.sql");

/// Give the crate that invokes it the tests of `$schema`: that a new
/// database takes the schema its migrations make, and that its records'
/// pins and migration samples hold.
#[macro_export]
macro_rules! schema_tests {
    ($schema:expr) => {
        #[test]
        fn a_new_database_takes_the_schema_the_migrations_make()
        -> $crate::__private::anyhow::Result<()> {
            $crate::test_support::schemas::generated::check(&$schema)
        }

        #[test]
        fn the_marked_pinned_and_sampled_columns_are_one_set()
        -> $crate::__private::anyhow::Result<()> {
            $crate::test_support::records::check_columns(&$schema)
        }

        #[test]
        fn each_migration_sample_migrates_into_its_columns_golden_samples()
        -> $crate::__private::anyhow::Result<()> {
            $crate::test_support::schemas::samples::check(&$schema)
        }
    };
}

/// A database of [`FLOOR_RELEASE`](crate::schema::FLOOR_RELEASE), which
/// records core's version as `PRAGMA user_version`.
pub fn at_floor() -> Result<Connection> {
    let db = Connection::open_in_memory()?;
    db.pragma_update(None, "foreign_keys", true)?;
    db.execute_batch(FLOOR_SCHEMA)?;
    db.pragma_update(None, "user_version", CORE.floor.version())?;
    Ok(db)
}

/// The schemas a check of `schema` migrates: core, and `schema` when it is
/// another.
pub fn checked(schema: &'static Schema) -> Vec<&'static Schema> {
    match schema.name == CORE.name {
        true => vec![&CORE],
        false => vec![&CORE, schema],
    }
}

/// A new database with each of `schemas`, which start with core.
pub fn created(schemas: &[&Schema]) -> Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db.pragma_update(None, "foreign_keys", true)?;
    migrate(&mut db, schemas)?;
    Ok(db)
}

/// Bring `db`, such as a [`samples::quiet_floor`], to `version` of
/// `schema`, core to its end before it, as a test of one of the schema's
/// migrations does.
pub fn migrate_to(db: &mut Connection, schema: &'static Schema, version: i64) -> Result<()> {
    samples::reach(db, &checked(schema), schema.name, version)
}

/// The tables and views of `db`, as the objects of its schema name them.
pub fn objects(db: &Connection) -> Result<BTreeSet<String>> {
    let mut statement = db.prepare("SELECT DISTINCT tbl_name FROM sqlite_schema")?;
    let names = statement.query_map([], |row| row.get(0))?;
    Ok(names.collect::<rusqlite::Result<_>>()?)
}

/// The tables and views of `schema`: those its generated schema makes.
pub fn owned(schema: &'static Schema) -> Result<BTreeSet<String>> {
    let with_core = objects(&created(&checked(schema))?)?;
    if schema.name == CORE.name {
        return Ok(with_core);
    }
    let core = objects(&created(&[&CORE])?)?;
    Ok(with_core.difference(&core).cloned().collect())
}

/// The directory of the package that declares `schema`, found from the
/// testing package's, which lies in the same workspace.
pub fn package_dir(schema: &Schema) -> Result<PathBuf> {
    // Read at run time: a test binary a workspace keeps from its seed build
    // was compiled in the seed's checkout.
    let testing = std::env::var_os("CARGO_MANIFEST_DIR").context("no CARGO_MANIFEST_DIR")?;
    let Some(package) = (PathBuf::from(testing).ancestors())
        .map(|dir| dir.join(schema.package))
        .find(|package| package.join("Cargo.toml").is_file())
    else {
        bail!("no {} above the testing package", schema.package);
    };
    Ok(package)
}
