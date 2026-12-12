//! What holds across the schemas: each table's references and each
//! migration's writes stay within its own schema, core and the change
//! log.
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_store::test_support::schemas::{created, generated, owned, writes};
use shoal_store::{CORE, Schema};

use super::SCHEMAS;

/// Core, then every other schema.
fn all() -> Vec<&'static Schema> {
    std::iter::once(&CORE)
        .chain(SCHEMAS.iter().copied())
        .collect()
}

/// The schema that owns each table and view, by its name.
fn owners() -> Result<BTreeMap<String, &'static str>> {
    let mut owners = BTreeMap::new();
    for schema in all() {
        owners.extend(owned(schema)?.into_iter().map(|table| (table, schema.name)));
    }
    Ok(owners)
}

#[test]
fn a_new_database_takes_what_every_schema_s_migrations_make() -> Result<()> {
    generated::check_together(&all())
}

/// The tables of the change log, its snapshots and the schemas' versions.
const LOG_TABLES: &[&str] = &[
    "dictionaries",
    "log",
    "log_block_kinds",
    "log_blocks",
    "log_forgotten",
    "schema_versions",
    "snapshots",
];

/// The tables whose rows migrations moved into records, which stay unread
/// until the floor passes the migrations of other schemas that read them
/// (#5137, #5223).
const KEPT_FOR_THE_FLOOR: &[&str] = &[
    "access_requests",
    "agent_queue",
    "ci_jobs",
    "claims",
    "demos",
    "executions",
    "moving_spaces",
    "ports",
    "removed_spaces",
    "repositories",
    "repository_operations",
    "resource_leases",
    "resource_pools",
    "simulators",
    "space_agent_state",
    "space_completion",
    "space_issue",
    "space_items",
    "space_operations",
    "space_reads",
    "space_review",
    "space_turn_retries",
    "spaces",
    "threads",
    "workspace_renames",
    "workspaces",
];

#[test]
fn a_new_database_keeps_only_the_log_s_tables_and_those_kept_for_the_floor() -> Result<()> {
    let db = created(&all())?;
    let mut statement = db.prepare(
        "SELECT type,name FROM sqlite_schema
            WHERE type IN ('table','view','trigger') AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let items = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut other = Vec::new();
    for item in items {
        let (kind, name): (String, String) = item?;
        let allowed =
            LOG_TABLES.contains(&name.as_str()) || KEPT_FOR_THE_FLOOR.contains(&name.as_str());
        if kind != "table" || !allowed {
            other.push(format!("{kind} {name}"));
        }
    }
    assert!(
        other.is_empty(),
        "state lives in record kinds, which the store derives from the log:\n{}",
        other.join("\n")
    );
    Ok(())
}

#[test]
fn a_table_references_only_its_own_schema_s_tables_and_core_s() -> Result<()> {
    let owners = owners()?;
    let db = created(&all())?;
    let mut statement = db.prepare(
        "SELECT m.name, f.\"table\" FROM sqlite_schema m, pragma_foreign_key_list(m.name) f
            WHERE m.type='table'",
    )?;
    let references = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut crossing = Vec::new();
    for reference in references {
        let (table, referenced): (String, String) = reference?;
        let (from, to) = (owners.get(&table), owners.get(&referenced));
        if from != to && to != Some(&CORE.name) {
            crossing.push(format!(
                "{table} ({from:?}) references {referenced} ({to:?})"
            ));
        }
    }
    assert!(
        crossing.is_empty(),
        "a reference across schemas needs its table in core:\n{}",
        crossing.join("\n")
    );
    Ok(())
}

#[test]
fn a_migration_writes_only_its_own_schema_s_tables() -> Result<()> {
    let owners = owners()?;
    let mut foreign = Vec::new();
    for written in writes::by_migration(&all())? {
        for table in &written.tables {
            let owner = owners.get(table).copied();
            let logged = shoal_store::log::TABLES.contains(&table.as_str());
            if owner.is_some_and(|owner| owner != written.schema) && !logged {
                foreign.push(format!(
                    "{} migration {} writes {table} of the {} schema",
                    written.schema,
                    written.version,
                    owner.unwrap_or_default()
                ));
            }
        }
    }
    assert!(foreign.is_empty(), "{}", foreign.join("\n"));
    Ok(())
}
