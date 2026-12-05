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
            let handed = written.schema == CORE.name && CORE.handed_over_to(table).is_some();
            let logged = shoal_store::log::TABLES.contains(&table.as_str());
            if owner.is_some_and(|owner| owner != written.schema) && !handed && !logged {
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
