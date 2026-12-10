//! Bring a database to the version of each schema this build writes: core
//! first, then the others in their order.
use anyhow::{Context, Result, bail, ensure};
use rusqlite::Connection;

use super::versions::{self, Recorded};
use super::{ABSENT_AT_FLOOR, FLOOR_RELEASE, Migration, Schema};

/// Bring `db` to every schema of `schemas`, which start with core: a new
/// database takes their generated schemas, and another their migrations.
pub(crate) fn migrate(db: &mut Connection, schemas: &[&Schema]) -> Result<()> {
    // A migration rewrites what the store holds and changes no space, so
    // the triggers its writes fire journal nothing. The journal reads the
    // tables in this build's shapes, which an earlier version lacks.
    crate::journal::register_quiet(db)?;
    let migrated = migrate_registered(db, schemas);
    crate::journal::register(db)?;
    migrated
}

/// [`migrate`] with the functions the triggers call registered already,
/// which tests replace. The store then keeps the pages its deletions free
/// for giving back.
pub(crate) fn migrate_registered(db: &mut Connection, schemas: &[&Schema]) -> Result<()> {
    migrate_schemas(db, schemas)?;
    vacuum_incrementally(db)
}

/// Bring `db` to every schema of `schemas`: a new database takes their
/// generated schemas, and another their migrations.
fn migrate_schemas(db: &mut Connection, schemas: &[&Schema]) -> Result<()> {
    if is_new(db)? {
        // A new database takes this before its first table; another takes
        // it with the `VACUUM` of `vacuum_incrementally`.
        db.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
        return create_current(db, schemas);
    }
    let recorded = migratable(db, schemas)?;
    for schema in schemas {
        let version = start(schema, &recorded)?;
        migrate_between(db, schema, version, schema.version)?;
    }
    Ok(())
}

/// Have `db` keep the pages its deletions free for `PRAGMA
/// incremental_vacuum` to give back, rewriting it once with `VACUUM` when
/// it does not yet.
fn vacuum_incrementally(db: &Connection) -> Result<()> {
    const INCREMENTAL: i64 = 2;
    let mode: i64 = db.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))?;
    if mode == INCREMENTAL {
        return Ok(());
    }
    db.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    db.execute_batch("VACUUM")
        .context("vacuum the state database")
}

/// Apply the migrations of `schema` in `db` up to the version `target`, the
/// schemas before it having taken theirs. Tests stop at a version to give
/// it rows in that version's shape.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn migrate_until(db: &mut Connection, schema: &Schema, target: i64) -> Result<()> {
    let recorded = versions::recorded(db)?;
    let version = start(schema, &recorded)?;
    migrate_between(db, schema, version, target)
}

/// Whether `db` holds nothing yet.
fn is_new(db: &Connection) -> Result<bool> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let objects: i64 = db.query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| row.get(0))?;
    Ok(version == 0 && objects == 0)
}

/// Give the new database `db` each generated schema of `schemas`. A schema
/// without migrations holds nothing, which a database records by lacking
/// it, as a migrated one does.
fn create_current(db: &mut Connection, schemas: &[&Schema]) -> Result<()> {
    let tx = db.transaction()?;
    for schema in schemas {
        (tx.execute_batch(schema.generated))
            .with_context(|| format!("create the current {} schema", schema.name))?;
        if schema.version != ABSENT_AT_FLOOR {
            versions::record(&tx, schema.name, schema.version)?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// The versions `db` records, refused unless the migrations of `schemas`
/// take each from there: one below its floor is left to [`FLOOR_RELEASE`],
/// and a newer one, or one of a schema this build lacks, to that version.
fn migratable(db: &Connection, schemas: &[&Schema]) -> Result<Recorded> {
    let recorded = versions::recorded(db)?;
    for schema in schemas {
        let version = holds(schema, &recorded);
        ensure!(
            version.is_some_and(|version| version >= schema.floor),
            "the state database was written by a Shoal version older than {FLOOR_RELEASE}, \
             whose schema this version migrates from; start Shoal {FLOOR_RELEASE} once \
             before this version"
        );
        ensure!(
            version.is_none_or(|version| version <= schema.version),
            "state database was written by a newer Shoal version"
        );
    }
    if let Some(unknown) = (recorded.keys()).find(|name| !schemas.iter().any(|s| s.name == *name)) {
        bail!("state database was written by a newer Shoal version, with the schema {unknown}");
    }
    Ok(recorded)
}

/// The version of `schema` that its migrations start from, which
/// `recorded` holds.
fn start(schema: &Schema, recorded: &Recorded) -> Result<i64> {
    (holds(schema, recorded))
        .with_context(|| format!("the state database records no {} schema", schema.name))
}

/// The version of `schema` a database that records `recorded` holds: none
/// of a schema it lacks, unless the floor lacked it too.
fn holds(schema: &Schema, recorded: &Recorded) -> Option<i64> {
    (recorded.get(schema.name).copied())
        .or((schema.floor == ABSENT_AT_FLOOR).then_some(ABSENT_AT_FLOOR))
}

/// Apply the migrations of `schema` after `version` up to `until`.
fn migrate_between(db: &mut Connection, schema: &Schema, version: i64, until: i64) -> Result<()> {
    for batch in batches_between(schema, version, until) {
        apply_batch(db, schema, &batch)?;
    }
    Ok(())
}

/// The migrations of `schema` after `version` up to `until`, in batches
/// that each share a transaction; a rebuild runs on its own.
fn batches_between(schema: &Schema, version: i64, until: i64) -> Vec<Vec<&Migration>> {
    let rebuilds = |target: &i64| schema.rebuilds.contains(target);
    let pending =
        (schema.migrations.iter()).filter(|(target, ..)| (version + 1..=until).contains(target));
    let mut batches: Vec<Vec<&Migration>> = Vec::new();
    for migration in pending {
        match batches.last_mut() {
            Some(batch)
                if !rebuilds(&migration.0)
                    && !batch.iter().any(|(target, ..)| rebuilds(target)) =>
            {
                batch.push(migration)
            }
            _ => batches.push(vec![migration]),
        }
    }
    batches
}

/// Apply `batch`, with foreign keys off while it rebuilds a table.
fn apply_batch(db: &mut Connection, schema: &Schema, batch: &[&Migration]) -> Result<()> {
    let rebuilds = (batch.iter()).any(|(target, ..)| schema.rebuilds.contains(target));
    if rebuilds {
        db.pragma_update(None, "foreign_keys", false)?;
    }
    let applied = apply(db, schema, batch, rebuilds);
    if rebuilds {
        db.pragma_update(None, "foreign_keys", true)?;
    }
    applied
}

/// Apply `batch` in one transaction, which a rebuild leaves only when every
/// foreign key still holds.
fn apply(db: &mut Connection, schema: &Schema, batch: &[&Migration], rebuilds: bool) -> Result<()> {
    let name = schema.name;
    let tx = db.transaction()?;
    for (target, sql, step) in batch {
        if let Some(step) = step {
            (step.prepare(&tx))
                .with_context(|| format!("prepare {name} schema migration {target}"))?;
        }
        tx.execute_batch(sql)
            .with_context(|| format!("apply {name} schema migration {target}"))?;
        if let Some(step) = step {
            (step.fill(&tx)).with_context(|| format!("fill {name} schema migration {target}"))?;
        }
        versions::record(&tx, name, *target)?;
    }
    if rebuilds {
        let violations: i64 =
            tx.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })?;
        ensure!(
            violations == 0,
            "a rebuilt table broke {violations} references"
        );
    }
    tx.commit()?;
    Ok(())
}
