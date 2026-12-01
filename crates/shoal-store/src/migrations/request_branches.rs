//! The fill of migration 381: each stored PR proposal, and each held push
//! of a workspace's branch, names the workspace branch it comes from.
//! Releases before it pushed and opened a PR only with the workspace's
//! branch under its own name, so a PR's head, and a push's destination that
//! is the workspace's branch, name that branch.
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

pub(super) fn fill(db: &Connection) -> Result<()> {
    let rows = db
        .prepare("SELECT id,space_id,record FROM access_requests")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, space, text) in rows {
        let mut record: Value = serde_json::from_str(&text)
            .with_context(|| format!("access_requests row {id} holds no JSON"))?;
        let branch = match &space {
            Some(space) => workspace_branch(db, space)?,
            None => None,
        };
        if bind(&mut record["specification"], branch.as_deref()) {
            db.execute(
                "UPDATE access_requests SET record=?2 WHERE id=?1",
                params![id, record.to_string()],
            )?;
        }
    }
    Ok(())
}

/// The branch the workspace `space` is on; none for a chat or a workspace
/// at a commit.
fn workspace_branch(db: &Connection, space: &str) -> Result<Option<String>> {
    let branch = db
        .query_row(
            "SELECT branch FROM workspaces WHERE id=?1",
            [space],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?;
    Ok(branch.flatten())
}

/// Give `specification` the workspace branch it binds, as a PR proposal's
/// head names it and a push of `branch` does; whether it changed.
fn bind(specification: &mut Value, branch: Option<&str>) -> bool {
    let Some(object) = specification.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    let head = object
        .get("pull")
        .and_then(|pull| pull["head"].as_str())
        .map(str::to_owned);
    if let Some(head) = head
        && !object.contains_key("branch")
    {
        object.insert("branch".into(), Value::String(head));
        changed = true;
    }
    // A PR proposal holds its push apart; a push request is the push.
    let push = match object.contains_key("pull") {
        true => object.get_mut("push").and_then(Value::as_object_mut),
        false => Some(object),
    };
    let Some(push) = push else {
        return changed;
    };
    if let (Some(branch), Some(destination)) =
        (branch, push.get("destination").and_then(Value::as_str))
        && destination == format!("refs/heads/{branch}")
        && !push.contains_key("source")
    {
        push.insert("source".into(), Value::String(branch.to_owned()));
        changed = true;
    }
    changed
}
