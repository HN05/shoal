use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;

use crate::CORE;
use crate::schema::{ABSENT_AT_FLOOR, FLOOR_RELEASE, Schema, migrate::migrate, versions};

pub mod generated;
pub mod samples;
#[cfg(feature = "test-support")]
pub mod writes;

/// The tests check that a new database takes the schema its migrations
/// make, and that its records' pins and migration samples hold.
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

pub fn at_floor(schema: &'static Schema) -> Result<Connection> {
    floor_of(&checked(schema))
}

/// `schemas` start with core. Each is the schema the release wrote, from
/// the fixture of the package that declares it, at its floor's version. It
/// lacks a schema the release lacked.
pub fn floor_of(schemas: &[&Schema]) -> Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db.pragma_update(None, "foreign_keys", true)?;
    let tx = db.transaction()?;
    let at_floor = (schemas.iter()).filter(|schema| schema.floor != ABSENT_AT_FLOOR);
    for schema in at_floor {
        let path = package_dir(schema)?.join(format!("tests/fixtures/schema_{FLOOR_RELEASE}.sql"));
        let sql =
            std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        (tx.execute_batch(&sql)).with_context(|| format!("make {}", path.display()))?;
        versions::record(&tx, schema.name, schema.floor)?;
    }
    tx.commit()?;
    Ok(db)
}

/// Core, and `schema` when it is another.
pub fn checked(schema: &'static Schema) -> Vec<&'static Schema> {
    match schema.name == CORE.name {
        true => vec![&CORE],
        false => vec![&CORE, schema],
    }
}

/// `schemas` start with core.
pub fn created(schemas: &[&Schema]) -> Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    db.pragma_update(None, "foreign_keys", true)?;
    migrate(&mut db, schemas)?;
    Ok(db)
}

/// Core goes to its end before it, as a test of one of the schema's
/// migrations does.
pub fn migrate_to(db: &mut Connection, schema: &'static Schema, version: i64) -> Result<()> {
    samples::reach(db, &checked(schema), schema.name, version)
}

/// As the objects of its schema name them.
pub fn objects(db: &Connection) -> Result<BTreeSet<String>> {
    let mut statement = db.prepare("SELECT DISTINCT tbl_name FROM sqlite_schema")?;
    let names = statement.query_map([], |row| row.get(0))?;
    Ok(names.collect::<rusqlite::Result<_>>()?)
}

/// Those its generated schema makes.
pub fn owned(schema: &'static Schema) -> Result<BTreeSet<String>> {
    let with_core = objects(&created(&checked(schema))?)?;
    if schema.name == CORE.name {
        return Ok(with_core);
    }
    let core = objects(&created(&[&CORE])?)?;
    Ok(with_core.difference(&core).cloned().collect())
}

/// Found from the testing package's, which lies in the same workspace.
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

/// Snapshot a fixture written in the shape that `kind` had at `version`,
/// so reopening the store runs its later record migrations.
pub async fn snapshot_as(store: &crate::Store, kind: &'static str, version: i64) -> Result<()> {
    store.take_snapshot().await?;
    store
        .run(move |db| {
            let changed = db.execute(
                "UPDATE snapshots SET version=?1 WHERE kind=?2",
                rusqlite::params![version, kind],
            )?;
            anyhow::ensure!(changed > 0, "the snapshot lacks {kind}");
            Ok(())
        })
        .await
}

/// Encoded as an upgrade keeps them, which a test hands a
/// [`Derive`](crate::schema::Derive) as its sources.
pub struct SourceRecords(
    std::collections::BTreeMap<String, std::collections::BTreeMap<crate::Key, Vec<u8>>>,
);

impl SourceRecords {
    /// Keyed by their position.
    pub fn new(kinds: &[(&str, Vec<serde_json::Value>)]) -> Result<Self> {
        let mut records = std::collections::BTreeMap::new();
        for (kind, values) in kinds {
            let mut encoded = std::collections::BTreeMap::new();
            for (position, value) in values.iter().enumerate() {
                let key = crate::Key::new(format!("{position:010}"));
                encoded.insert(key, rmp_serde::to_vec_named(value)?);
            }
            records.insert((*kind).to_owned(), encoded);
        }
        Ok(Self(records))
    }

    pub fn sources(&self) -> crate::schema::Sources<'_> {
        crate::schema::Sources::of(&self.0)
    }
}
