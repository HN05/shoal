//! The preparation of migration 435. A space's events, and the spaces that
//! events and removal records refer to, name the worktree a space has as a
//! `worktree` object instead of a kind beside its fields: an event's
//! `space_kind`, `path` and `branch`, and a reference's `kind` and
//! `branch`.
use anyhow::{Context, Result};
use rusqlite::types::Value as Key;
use rusqlite::{Connection, params};
use serde_json::{Map, Value};

pub(super) fn nest(db: &Connection) -> Result<()> {
    rewrite(
        db,
        (
            "SELECT id,record FROM space_events",
            "UPDATE space_events SET record=?2 WHERE id=?1",
        ),
        nested_event,
    )?;
    rewrite(
        db,
        (
            "SELECT space_id,record FROM removed_spaces",
            "UPDATE removed_spaces SET record=?2 WHERE space_id=?1",
        ),
        nested_removal,
    )
}

/// Write back each record that `select` reads, keyed by its first column,
/// which `change` changes, with `update`.
fn rewrite(
    db: &Connection,
    (select, update): (&str, &str),
    change: fn(&mut Value) -> bool,
) -> Result<()> {
    let rows = db
        .prepare(select)?
        .query_map([], |row| {
            Ok((row.get::<_, Key>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (key, text) in rows {
        let mut record: Value =
            serde_json::from_str(&text).with_context(|| format!("the record of {key:?}"))?;
        if change(&mut record) {
            db.execute(update, params![key, record.to_string()])?;
        }
    }
    Ok(())
}

/// Nest the worktree of the event `record` and of the spaces it refers to;
/// whether any named its kind.
fn nested_event(record: &mut Value) -> bool {
    let Some(event) = record.as_object_mut() else {
        return false;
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
    changed
}

/// Nest the worktree of the parent the removal `record` keeps; whether it
/// named its kind.
fn nested_removal(record: &mut Value) -> bool {
    nest_reference(record.get_mut("parent"))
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
