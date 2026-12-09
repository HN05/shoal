//! The Rust of the migration that moves the repositories into the store's
//! records. It builds each record in the shape the kind had at that
//! migration, with a type of its own, which later changes to the kind's
//! type leave alone.
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::Key;
use crate::kinds::{Kind, put_moved};
use crate::repositories::RepositoryKind;

/// A repository as the kind `repositories` first held it.
#[derive(Serialize)]
struct Repository {
    id: String,
    number: i64,
    path: String,
    source: Value,
    last_used: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    workspaces_dir: Value,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    contribution: bool,
    #[serde(skip_serializing_if = "Value::is_null")]
    shared_url: Value,
    state: String,
}

/// Append a record for each repository, before the tables that refer to
/// it lose their foreign keys.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    // A repository's operation, a move or a removal, is where it stands.
    let mut statement = db.prepare(
        "SELECT id,number,path,name,contribution,record,
                COALESCE((SELECT CASE kind WHEN 'move' THEN 'moving' ELSE 'removing' END
                    FROM repository_operations WHERE subject=repositories.id),'registered')
            FROM repositories ORDER BY rowid",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, bool>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
        ))
    })?;
    for row in rows {
        let (id, number, path, name, contribution, record, state) = row?;
        let mut record: Value = serde_json::from_str(&record)?;
        let mut field = |name: &str| record.get_mut(name).map(Value::take).unwrap_or(Value::Null);
        let repository = Repository {
            source: field("source"),
            last_used: field("last_used"),
            workspaces_dir: field("workspaces_dir"),
            shared_url: field("shared_url"),
            id,
            number,
            path,
            name,
            contribution,
            state,
        };
        put_moved(
            db,
            <RepositoryKind as Kind>::NAME,
            &Key::new(&repository.id),
            None,
            &repository,
        )?;
    }
    Ok(())
}
