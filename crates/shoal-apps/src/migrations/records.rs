//! The Rust of the migration that moves the apps' tables into the store's
//! records. It builds each record in the shape the kinds had at that
//! migration, with types of its own, which later changes to the kinds'
//! types leave alone.
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use shoal_store::{Key, kinds::put_moved};

/// An entry as the kind `app_entries` first held it.
#[derive(Serialize)]
struct Entry {
    app: String,
    scope: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    device: String,
    key: String,
    content_type: Value,
    revision: Value,
    updated_at: Value,
    #[serde(with = "serde_bytes")]
    bytes: Vec<u8>,
}

/// The latest revision as the kind `app_revisions` first held it.
#[derive(Serialize)]
struct Latest {
    revision: Value,
}

/// Append a record for each entry and for the latest revision, before
/// their tables go.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT app,scope,device,key,bytes,record FROM app_entries ORDER BY rowid")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Vec<u8>>(4)?,
            row.get::<_, String>(5)?,
        ))
    })?;
    for row in rows {
        let (app, scope, device, key, bytes, record) = row?;
        let mut record: Value = serde_json::from_str(&record)?;
        let mut field = |name: &str| record.get_mut(name).map(Value::take).unwrap_or(Value::Null);
        let entry = Entry {
            content_type: field("content_type"),
            revision: field("revision"),
            updated_at: field("updated_at"),
            app,
            scope,
            device,
            key,
            bytes,
        };
        let id = Key::of(&[&entry.app, &entry.scope, &entry.device, &entry.key]);
        put_moved(db, "app_entries", &id, None, &entry)?;
    }
    let latest: String =
        db.query_row("SELECT record FROM app_revisions WHERE id=1", [], |row| {
            row.get(0)
        })?;
    let mut latest: Value = serde_json::from_str(&latest)?;
    let revision = latest
        .get_mut("revision")
        .map(Value::take)
        .unwrap_or(Value::Null);
    // No record reads as revision 0, as a new database starts.
    if revision.as_u64() == Some(0) {
        return Ok(());
    }
    put_moved(
        db,
        "app_revisions",
        &Key::new("latest"),
        None,
        &Latest { revision },
    )
}
