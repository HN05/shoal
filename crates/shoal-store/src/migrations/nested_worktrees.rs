//! The preparation of migration 435. A space's events, and the spaces that
//! events and removal records refer to, name the worktree a space has as a
//! `worktree` object instead of a kind beside its fields: an event's
//! `space_kind`, `path` and `branch`, and a reference's `kind` and
//! `branch`.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Map, Value};

pub(super) fn nest(db: &Connection) -> Result<()> {
    nest_events(db)?;
    nest_removals(db)
}

/// Rewrite each event of a space, and the spaces it refers to.
fn nest_events(db: &Connection) -> Result<()> {
    for (id, text) in rows::<i64>(db, "SELECT id,record FROM space_events")? {
        let mut record: Value =
            serde_json::from_str(&text).with_context(|| format!("space_events row {id}"))?;
        let Some(event) = record.as_object_mut() else {
            continue;
        };
        let mut changed = nest_event(event);
        for field in ["parent", "child"] {
            changed |= nest_reference(event.get_mut(field));
        }
        if let Some(Value::Object(absorb)) = event.get_mut("absorb") {
            changed |= nest_reference(absorb.get_mut("space"));
            if let Some(Value::Array(children)) = absorb.get_mut("children") {
                for child in children {
                    changed |= nest_reference(Some(child));
                }
            }
        }
        if changed {
            db.execute(
                "UPDATE space_events SET record=?2 WHERE id=?1",
                params![id, record.to_string()],
            )?;
        }
    }
    Ok(())
}

/// Rewrite the parent each removal record keeps.
fn nest_removals(db: &Connection) -> Result<()> {
    for (id, text) in rows::<String>(db, "SELECT space_id,record FROM removed_spaces")? {
        let mut record: Value =
            serde_json::from_str(&text).with_context(|| format!("removed_spaces row {id}"))?;
        if nest_reference(record.get_mut("parent")) {
            db.execute(
                "UPDATE removed_spaces SET record=?2 WHERE space_id=?1",
                params![id, record.to_string()],
            )?;
        }
    }
    Ok(())
}

/// Move the worktree fields of the event of a space with one under
/// `worktree`, dropping `space_kind`; whether the event named its kind.
fn nest_event(event: &mut Map<String, Value>) -> bool {
    let Some(kind) = event.remove("space_kind") else {
        return false;
    };
    if kind == "workspace" {
        let mut worktree = Map::new();
        for field in ["path", "branch"] {
            worktree.insert(field.into(), event.remove(field).unwrap_or(Value::Null));
        }
        event.insert("worktree".into(), Value::Object(worktree));
    }
    true
}

/// Move the branch of a reference to a space with a worktree under
/// `worktree`, dropping `kind`; whether it named its kind.
fn nest_reference(reference: Option<&mut Value>) -> bool {
    let Some(Value::Object(reference)) = reference else {
        return false;
    };
    let Some(kind) = reference.remove("kind") else {
        return false;
    };
    if kind == "workspace" {
        let mut worktree = Map::new();
        if let Some(branch) = reference
            .remove("branch")
            .filter(|branch| !branch.is_null())
        {
            worktree.insert("branch".into(), branch);
        }
        reference.insert("worktree".into(), Value::Object(worktree));
    }
    true
}

/// The key and record of each row `sql` selects.
fn rows<K: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> Result<Vec<(K, String)>> {
    Ok(db
        .prepare(sql)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
