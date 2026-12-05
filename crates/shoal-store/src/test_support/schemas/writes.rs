//! The tables each migration writes, which SQLite's authorizer reports as
//! it prepares the migration's statements and those of the triggers they
//! fire.
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

use super::floor_of;
use crate::schema::{Schema, migrate::migrate_until};

/// The tables and views one migration of a schema writes.
pub struct Written {
    pub schema: &'static str,
    pub version: i64,
    pub tables: BTreeSet<String>,
}

/// What each migration of `schemas`, which start with core, writes from the
/// floor, in the order they run. The store's own bookkeeping of versions
/// is left out.
pub fn by_migration(schemas: &[&'static Schema]) -> Result<Vec<Written>> {
    let mut db = floor_of(schemas)?;
    crate::journal::register(&db)?;
    let written = Arc::new(Mutex::new(BTreeSet::new()));
    let recorded = Arc::clone(&written);
    db.authorizer(Some(move |context: AuthContext<'_>| {
        if let Some(table) = target(&context.action)
            && table != "schema_versions"
            && !table.starts_with("sqlite_")
        {
            let mut tables = recorded.lock().unwrap_or_else(|poison| poison.into_inner());
            tables.insert(table.to_owned());
        }
        Authorization::Allow
    }))?;
    let mut found = Vec::new();
    for schema in schemas {
        for (version, ..) in schema.migrations {
            migrate_until(&mut db, schema, *version)?;
            let mut tables = written.lock().unwrap_or_else(|poison| poison.into_inner());
            found.push(Written {
                schema: schema.name,
                version: *version,
                tables: std::mem::take(&mut tables),
            });
        }
    }
    Ok(found)
}

/// The table or view `action` writes, if any.
fn target<'a>(action: &AuthAction<'a>) -> Option<&'a str> {
    match *action {
        AuthAction::Insert { table_name }
        | AuthAction::Update { table_name, .. }
        | AuthAction::Delete { table_name }
        | AuthAction::CreateTable { table_name }
        | AuthAction::DropTable { table_name }
        | AuthAction::AlterTable { table_name, .. }
        | AuthAction::CreateIndex { table_name, .. }
        | AuthAction::DropIndex { table_name, .. }
        | AuthAction::CreateTrigger { table_name, .. }
        | AuthAction::DropTrigger { table_name, .. } => Some(table_name),
        AuthAction::CreateView { view_name } | AuthAction::DropView { view_name } => {
            Some(view_name)
        }
        _ => None,
    }
}
