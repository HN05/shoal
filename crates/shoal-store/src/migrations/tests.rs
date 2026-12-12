use super::*;
use anyhow::Result;
use rusqlite::Connection;

use crate::schema::migrate;
use crate::test_support::schemas::generated::{Contents, contents, rows};

crate::schema_tests!(CORE);

crate::stored_record! {
    /// What core's executions table, which no build reads since its rows
    /// moved into records, keeps beside an execution's space and state.
    ExecutionTableRecord(crate::StoredExecution) in executions.record;
    samples = crate::executions::tests::details();
}

crate::stored_record! {
    /// A job of the runner, as core's agent queue table, which no build
    /// reads since its rows moved into records, keeps it.
    JobTableRecord(crate::jobs::StoredJob) in agent_queue.job;
    samples = crate::jobs::tests::samples();
}

/// Bring `db` to every schema of core, as the store opens it.
fn migrate(db: &mut Connection) -> Result<()> {
    migrate::migrate(db, &[&CORE])
}

/// A database of [`FLOOR_RELEASE`](crate::schema::FLOOR_RELEASE)'s core.
fn at_floor() -> Result<Connection> {
    crate::test_support::schemas::at_floor(&CORE)
}

/// A database of [`FLOOR_RELEASE`](crate::schema::FLOOR_RELEASE) that has
/// taken every migration.
fn migrated() -> Result<Connection> {
    let mut db = at_floor()?;
    migrate(&mut db)?;
    Ok(db)
}

/// Apply core's migrations of `db` up to `version` with triggers that
/// journal nothing, as [`migrate`] applies them all: the journal reads the
/// tables in this build's shapes, which an earlier version's rows lack.
fn migrate_to(db: &mut Connection, version: i64) -> Result<()> {
    crate::journal::register_quiet(db)?;
    migrate::migrate_until(db, &CORE, version)
}

/// The record of each event the journal keeps, oldest first, as JSON.
fn journal_records(db: &Connection) -> Result<Vec<serde_json::Value>> {
    let all = crate::log::Query {
        class: Some(crate::log::EntryClass::Journal),
        ..crate::log::Query::after(crate::log::Sequence::START, u32::MAX)
    };
    (crate::log::entries(db, &all)?.into_iter())
        .filter_map(|entry| entry.body)
        .map(|body| body.json())
        .collect()
}

#[test]
fn a_migration_s_writes_journal_nothing() -> Result<()> {
    // Migration 436 records the system space, whose triggers journal.
    let db = migrated()?;
    assert_eq!(journal_records(&db)?, Vec::<serde_json::Value>::new());
    Ok(())
}

/// Everything `db` holds.
fn everything(db: &Connection) -> Result<Contents> {
    contents(db, |_| true)
}

/// How `db` keeps the pages its deletions free: 2 is incremental.
fn auto_vacuum(db: &Connection) -> Result<i64> {
    Ok(db.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))?)
}

#[test]
fn migrated_and_new_databases_keep_freed_pages_for_incremental_vacuum() -> Result<()> {
    let older = at_floor()?;
    assert_eq!(auto_vacuum(&older)?, 0);
    assert_eq!(auto_vacuum(&migrated()?)?, 2);
    assert_eq!(auto_vacuum(&crate::test_support::migrated()?)?, 2);
    Ok(())
}

#[test]
fn a_database_older_than_the_floor_is_refused_without_changes() -> Result<()> {
    let mut older = at_floor()?;
    older.execute(
        "UPDATE schema_versions SET version=version-1 WHERE name='core'",
        [],
    )?;
    // A release before the table of versions recorded core's version alone.
    let mut unversioned = at_floor()?;
    unversioned.execute_batch("DROP TABLE schema_versions")?;
    unversioned.pragma_update(None, "user_version", CORE.floor)?;
    for db in [&mut older, &mut unversioned] {
        let before = everything(db)?;
        let error = migrate(db).unwrap_err();
        let error = format!("{error:#}");
        assert!(error.contains(crate::schema::FLOOR_RELEASE), "{error}");
        assert!(everything(db)? == before);
    }
    Ok(())
}

#[test]
fn a_database_newer_than_this_version_is_refused_without_changes() -> Result<()> {
    let mut db = migrated()?;
    db.execute(
        "UPDATE schema_versions SET version=version+1 WHERE name='core'",
        [],
    )?;
    let before = everything(&db)?;
    assert!(migrate(&mut db).is_err());
    assert!(everything(&db)? == before);
    Ok(())
}

#[test]
fn a_database_with_a_schema_this_version_lacks_is_refused_without_changes() -> Result<()> {
    let mut db = migrated()?;
    db.execute(
        "INSERT INTO schema_versions(name,version) VALUES ('later',1)",
        [],
    )?;
    let before = everything(&db)?;
    let error = format!("{:#}", migrate(&mut db).unwrap_err());
    assert!(error.contains("later"), "{error}");
    assert!(everything(&db)? == before);
    Ok(())
}

/// A schema that [`FLOOR_RELEASE`](crate::schema::FLOOR_RELEASE) lacked,
/// whose one migration makes its table.
static LATER: crate::Schema = crate::Schema {
    name: "later",
    package: "crates/shoal-store",
    version: 1,
    floor: crate::schema::ABSENT_AT_FLOOR,
    migrations: &[(1, "CREATE TABLE later_notes(id INTEGER PRIMARY KEY);", None)],
    rebuilds: &[],
    generated: "CREATE TABLE later_notes(id INTEGER PRIMARY KEY);",
    kinds: &[],
    table_references: &[],
};

#[test]
fn a_database_without_a_schema_the_floor_lacked_takes_its_migrations() -> Result<()> {
    let mut db = migrated()?;
    migrate::migrate(&mut db, &[&CORE, &LATER])?;
    let version: i64 = db.query_row(
        "SELECT version FROM schema_versions WHERE name='later'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(version, 1);
    assert!(crate::exists(
        &db,
        "SELECT 1 FROM sqlite_schema WHERE name='later_notes'",
        []
    )?);
    Ok(())
}

#[test]
fn a_database_without_a_schema_the_floor_had_is_refused() -> Result<()> {
    let older = crate::Schema { floor: 1, ..LATER };
    let older: &'static crate::Schema = Box::leak(Box::new(older));
    let mut db = migrated()?;
    let before = everything(&db)?;
    let error = format!(
        "{:#}",
        migrate::migrate(&mut db, &[&CORE, older]).unwrap_err()
    );
    assert!(error.contains(crate::schema::FLOOR_RELEASE), "{error}");
    assert!(everything(&db)? == before);
    Ok(())
}

#[test]
fn a_failed_migration_rolls_back_every_step_of_its_batch() -> Result<()> {
    let mut db = at_floor()?;
    // Migration 438 creates this table, after 436 and 437 in its batch.
    db.execute_batch("CREATE TABLE log_blocks (id INTEGER PRIMARY KEY);")?;
    let before = everything(&db)?;
    assert!(migrate(&mut db).is_err());
    assert!(everything(&db)? == before);
    Ok(())
}

mod journal_forgotten;
mod repository_numbers;
mod run_ends;
mod schema;
mod setup_mode;
mod step_numbers;
mod system_space;
mod worktree_numbers;
