//! The Rust of the migration that moves core's own tables into the store's
//! records. It builds each record as JSON in the shape the kinds had at
//! that migration, which later changes to the kinds' types leave alone.
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;

use crate::{
    Key,
    kinds::{put_moved, put_moved_at},
};

/// Append a record for each handoff, applied report and space that reached
/// the journal's bound, before their tables go.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_handoffs(db)?;
    move_applied_reports(db)?;
    move_journal_bounds(db)
}

/// Each handoff, numbered in its space by its row's ID.
fn move_handoffs(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id,space_id,session,record FROM agent_handoffs")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut handoff = object(&row.get::<_, String>(3)?)?;
        handoff.insert("space_id".into(), Value::from(space.as_str()));
        handoff.insert("number".into(), Value::from(id));
        if let Some(session) = row.get::<_, Option<String>>(2)? {
            handoff.insert("session".into(), Value::from(session));
        }
        let key = Key::of(&[&space, &id.to_string()]);
        put_moved(
            db,
            "agent_handoffs",
            &key,
            Some(&SpaceId::from(space)),
            &handoff,
        )?;
    }
    Ok(())
}

/// Each report the daemon applied, with when.
fn move_applied_reports(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id,applied_at FROM applied_reports")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, applied_at): (String, i64) = (row.get(0)?, row.get(1)?);
        let report = Map::from_iter([
            ("id".to_owned(), Value::from(id.as_str())),
            ("applied_at".to_owned(), Value::from(applied_at)),
        ]);
        put_moved(db, "applied_reports", &Key::new(id), None, &report)?;
    }
    Ok(())
}

/// Each space whose journal reached the bound.
fn move_journal_bounds(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,kind,alerted FROM journal_bounds")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, kind): (String, String) = (row.get(0)?, row.get(1)?);
        let mut reached = Map::from_iter([
            ("space_id".to_owned(), Value::from(space.as_str())),
            ("kind".to_owned(), Value::from(kind)),
        ]);
        if row.get::<_, bool>(2)? {
            reached.insert("alerted".into(), Value::from(true));
        }
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "journal_bounds",
            &key,
            Some(&SpaceId::from(space)),
            &reached,
        )?;
    }
    Ok(())
}

/// Append a record for each space's reported turn state and turn retry,
/// before their tables go.
pub(super) fn move_turns_into_records(db: &Connection) -> Result<()> {
    move_agent_states(db)?;
    move_turn_retries(db)
}

/// Each space's state, with the execution that reported it.
fn move_agent_states(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,state,execution_id FROM space_agent_state")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, state): (String, String) = (row.get(0)?, row.get(1)?);
        let mut reported = Map::from_iter([
            ("space_id".to_owned(), Value::from(space.as_str())),
            ("state".to_owned(), Value::from(state)),
        ]);
        if let Some(execution) = row.get::<_, Option<String>>(2)? {
            reported.insert("execution_id".into(), Value::from(execution));
        }
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "space_agent_state",
            &key,
            Some(&SpaceId::from(space)),
            &reported,
        )?;
    }
    Ok(())
}

/// Each space's retry, with the execution it retries.
fn move_turn_retries(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT space_id,execution_id,delivered FROM space_turn_retries")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, execution): (String, String) = (row.get(0)?, row.get(1)?);
        let mut retry = Map::from_iter([
            ("space_id".to_owned(), Value::from(space.as_str())),
            ("execution_id".to_owned(), Value::from(execution)),
        ]);
        if row.get::<_, bool>(2)? {
            retry.insert("delivered".into(), Value::from(true));
        }
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "space_turn_retries",
            &key,
            Some(&SpaceId::from(space)),
            &retry,
        )?;
    }
    Ok(())
}

/// Append a record for each space's link to a parent besides space 0,
/// before the table goes: a space without one is top-level.
pub(super) fn move_parent_links(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT space_id,parent_id,record FROM space_parents
            WHERE parent_id<>'00000000-0000-0000-0000-000000000000'",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, parent): (String, String) = (row.get(0)?, row.get(1)?);
        let mut link = object(&row.get::<_, String>(2)?)?;
        link.insert("space_id".into(), Value::from(space.as_str()));
        link.insert("parent_id".into(), Value::from(parent));
        put_moved(
            db,
            "space_parents",
            &Key::new(space.as_str()),
            Some(&SpaceId::from(space)),
            &link,
        )?;
    }
    Ok(())
}

/// Append a record for each space but the built-in ones, which every
/// store holds, and for each workspace, each at its space's creation,
/// before the readers move to them. Core keeps both tables, unread, until
/// the floor passes this migration.
pub(super) fn move_spaces(db: &Connection) -> Result<()> {
    move_space_rows(db)?;
    move_workspaces(db)
}

/// Each space but the built-in ones, at its creation.
fn move_space_rows(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT id,repository_id,number,narrowing,root_dir,disposable,task,record FROM spaces
            WHERE id NOT IN (?1,?2)",
    )?;
    let mut rows = statement.query(SpaceId::BUILT_IN)?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let mut space = object(&row.get::<_, String>(7)?)?;
        let at = created_at(&space);
        space.insert("id".into(), Value::from(id.as_str()));
        insert_some(
            &mut space,
            "repository_id",
            row.get::<_, Option<String>>(1)?,
        );
        insert_some(&mut space, "number", row.get::<_, Option<i64>>(2)?);
        if let Some(narrowing) = row.get::<_, Option<String>>(3)? {
            space.insert("narrowing".into(), serde_json::from_str(&narrowing)?);
        }
        insert_some(&mut space, "root_dir", row.get::<_, Option<String>>(4)?);
        if row.get::<_, bool>(5)? {
            space.insert("disposable".into(), Value::from(true));
        }
        insert_some(&mut space, "task", row.get::<_, Option<String>>(6)?);
        let key = Key::new(id.as_str());
        put_moved_at(db, at, "spaces", &key, Some(&SpaceId::from(id)), &space)?;
    }
    Ok(())
}

/// Each workspace, at its space's creation.
fn move_workspaces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT w.id,w.path,w.worktree_number,w.state,w.branch,w.start_commit,w.made_for,
            w.base_commit,w.base_ref,w.git_dir,w.base_workspace_id,w.pending_plan IS NOT NULL,
            w.setup_finished,w.setup_skipped,w.builds_on,w.record,s.record
            FROM workspaces w JOIN spaces s USING(id)",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let mut workspace = object(&row.get::<_, String>(15)?)?;
        let at = created_at(&object(&row.get::<_, String>(16)?)?);
        workspace.insert("id".into(), Value::from(id.as_str()));
        workspace.insert("path".into(), Value::from(row.get::<_, String>(1)?));
        workspace.insert("worktree_number".into(), Value::from(row.get::<_, i64>(2)?));
        workspace.insert("state".into(), Value::from(row.get::<_, String>(3)?));
        workspace.insert("head".into(), head(row)?);
        workspace.insert("checkout".into(), checkout(row)?);
        insert_some(
            &mut workspace,
            "base_workspace_id",
            row.get::<_, Option<String>>(10)?,
        );
        for (at_column, field) in [(12, "setup_finished"), (13, "setup_skipped")] {
            if row.get::<_, bool>(at_column)? {
                workspace.insert(field.into(), Value::from(true));
            }
        }
        insert_some(&mut workspace, "builds_on", row.get::<_, Option<i64>>(14)?);
        let key = Key::new(id.as_str());
        put_moved_at(
            db,
            at,
            "workspaces",
            &key,
            Some(&SpaceId::from(id)),
            &workspace,
        )?;
    }
    Ok(())
}

/// The head of the workspace `row` selects: its branch, or else the commit
/// it started at, with what it was made for.
fn head(row: &rusqlite::Row<'_>) -> Result<Value> {
    if let Some(branch) = row.get::<_, Option<String>>(4)? {
        return Ok(serde_json::json!({ "branch": branch }));
    }
    let mut commit = Map::new();
    commit.insert("commit".into(), Value::from(row.get::<_, String>(5)?));
    if let Some(made_for) = row.get::<_, Option<String>>(6)? {
        commit.insert("made_for".into(), serde_json::from_str(&made_for)?);
    }
    Ok(serde_json::json!({ "commit": commit }))
}

/// The checkout of the workspace `row` selects: pending while it keeps the
/// plan of its creation, else created.
fn checkout(row: &rusqlite::Row<'_>) -> Result<Value> {
    let mut checkout = Map::new();
    if let Some(commit) = row.get::<_, Option<String>>(7)? {
        let mut base = Map::new();
        base.insert("commit".into(), Value::from(commit));
        insert_some(&mut base, "reference", row.get::<_, Option<String>>(8)?);
        checkout.insert("base".into(), Value::Object(base));
    }
    insert_some(&mut checkout, "git_dir", row.get::<_, Option<String>>(9)?);
    let stage = match row.get::<_, bool>(11)? {
        true => "pending",
        false => "created",
    };
    Ok(serde_json::json!({ stage: checkout }))
}

/// When the space whose record `space` is was created; never for none.
fn created_at(space: &Map<String, Value>) -> shoal_protocol::time::UnixTime {
    let seconds = space
        .get("created_at")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    shoal_protocol::time::UnixTime::from_seconds(seconds)
}

/// Set `field` of `record` to `value` while there is one.
fn insert_some(record: &mut Map<String, Value>, field: &str, value: Option<impl Into<Value>>) {
    if let Some(value) = value {
        record.insert(field.into(), value.into());
    }
}

/// The JSON object `text` holds.
fn object(text: &str) -> Result<Map<String, Value>> {
    match serde_json::from_str(text).context("read a stored record")? {
        Value::Object(object) => Ok(object),
        other => bail!("a record holds {other}, not an object"),
    }
}

/// Each execution, numbered by its row's order, before core stops reading
/// its table.
pub(super) fn move_executions(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT rowid,id,space_id,state,record FROM executions ORDER BY rowid")?;
    let mut rows = statement.query([])?;
    let mut last = 0;
    while let Some(row) = rows.next()? {
        let (number, id, space): (i64, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut execution = object(&row.get::<_, String>(4)?)?;
        execution.insert("id".into(), Value::from(id.as_str()));
        execution.insert("space_id".into(), Value::from(space.as_str()));
        execution.insert("state".into(), Value::from(row.get::<_, String>(3)?));
        execution.insert("number".into(), Value::from(number));
        let space = SpaceId::from(space);
        put_moved(db, "executions", &Key::new(id), Some(&space), &execution)?;
        last = number;
    }
    if last > 0 {
        crate::kind_ids::moved(db, "executions", last)?;
    }
    Ok(())
}

/// Each attached file, under its ID, and how long each removed space's
/// files stay, before core stops reading their tables. The files' IDs go
/// on from the last one their table's `AUTOINCREMENT` gave.
pub(super) fn move_space_files(db: &Connection) -> Result<()> {
    move_file_rows(db)?;
    continue_file_ids(db)?;
    move_removed_files(db)
}

/// Each attached file, under its ID.
fn move_file_rows(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT id,space_id,parent_id,repository_id,root_dir,path,attached_by,session,record
            FROM space_files ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (id, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut file = object(&row.get::<_, String>(8)?)?;
        file.insert("id".into(), Value::from(id));
        file.insert("space_id".into(), Value::from(space.as_str()));
        file.insert("parent_id".into(), Value::from(row.get::<_, String>(2)?));
        insert_some(&mut file, "repository_id", row.get::<_, Option<String>>(3)?);
        insert_some(&mut file, "root_dir", row.get::<_, Option<String>>(4)?);
        file.insert("path".into(), Value::from(row.get::<_, String>(5)?));
        // A row without its attacher, as a sample of another column
        // leaves it, counts as the user's.
        let attached_by = match row.get::<_, Option<String>>(6)? {
            Some(attached_by) => Value::Object(object(&attached_by)?),
            None => serde_json::json!({"kind": "user"}),
        };
        file.insert("attached_by".into(), attached_by);
        if let Some(session) = row.get::<_, Option<String>>(7)? {
            file.insert("session".into(), Value::Object(object(&session)?));
        }
        let key = Key::new(id.to_string());
        put_moved(db, "space_files", &key, Some(&SpaceId::from(space)), &file)?;
    }
    Ok(())
}

/// Have the files' IDs go on from the last one their table gave.
fn continue_file_ids(db: &Connection) -> Result<()> {
    let last: Option<i64> = db
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='space_files'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(last) = last.filter(|last| *last > 0) {
        crate::kind_ids::moved(db, "space_files", last)?;
    }
    Ok(())
}

/// How long each removed space's files stay.
fn move_removed_files(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,expires_at FROM removed_space_files")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut files = Map::new();
        files.insert("space_id".into(), Value::from(space.as_str()));
        files.insert("expires_at".into(), Value::from(row.get::<_, i64>(1)?));
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "removed_space_files",
            &key,
            Some(&SpaceId::from(space)),
            &files,
        )?;
    }
    Ok(())
}

/// Each removed space's ID, repository and expiry, which other subsystems
/// read, before core stops reading their table. The order of their rows
/// numbers them, and later records go on from the last.
pub(super) fn move_removed_spaces(db: &Connection) -> Result<()> {
    let last = move_removed_space_rows(db)?;
    if last > 0 {
        crate::kind_ids::moved(db, "removed_spaces", last)?;
    }
    Ok(())
}

/// Each removed space, numbered by the order of its row; the last number.
fn move_removed_space_rows(db: &Connection) -> Result<i64> {
    let mut statement = db.prepare(
        "SELECT rowid,space_id,repository_id,expires_at FROM removed_spaces ORDER BY rowid",
    )?;
    let mut rows = statement.query([])?;
    let mut last = 0;
    while let Some(row) = rows.next()? {
        let (sequence, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut removed = Map::new();
        removed.insert("space_id".into(), Value::from(space.as_str()));
        removed.insert("sequence".into(), Value::from(sequence));
        insert_some(
            &mut removed,
            "repository_id",
            row.get::<_, Option<String>>(2)?,
        );
        removed.insert("expires_at".into(), Value::from(row.get::<_, i64>(3)?));
        let key = Key::new(space.as_str());
        put_moved(
            db,
            "removed_spaces",
            &key,
            Some(&SpaceId::from(space)),
            &removed,
        )?;
        last = sequence;
    }
    Ok(last)
}

/// Each entry of the agent queue, numbered by its row's sequence, before
/// core stops reading its table.
pub(super) fn move_queue(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT seq,id,kind,repository_id,execution_id,state,space_id,job,handle,scope_space_id
            FROM agent_queue ORDER BY seq",
    )?;
    let mut rows = statement.query([])?;
    let mut last = 0;
    while let Some(row) = rows.next()? {
        let number: i64 = row.get(0)?;
        let id: String = row.get(1)?;
        let mut entry = Map::from_iter([
            ("id".to_owned(), Value::from(id.as_str())),
            ("number".to_owned(), Value::from(number)),
            ("kind".to_owned(), Value::from(row.get::<_, String>(2)?)),
            ("state".to_owned(), Value::from(row.get::<_, String>(5)?)),
        ]);
        let texts = [
            ("repository_id", 3),
            ("execution_id", 4),
            ("space_id", 6),
            ("handle", 8),
            ("scope_space_id", 9),
        ];
        for (field, at) in texts {
            if let Some(text) = row.get::<_, Option<String>>(at)? {
                entry.insert(field.to_owned(), Value::from(text));
            }
        }
        if let Some(job) = row.get::<_, Option<String>>(7)? {
            entry.insert("job".to_owned(), Value::Object(object(&job)?));
        }
        let space = (row.get::<_, Option<String>>(6)?)
            .or(row.get::<_, Option<String>>(9)?)
            .map(SpaceId::from);
        put_moved(db, "agent_queue", &Key::new(id), space.as_ref(), &entry)?;
        last = number;
    }
    if last > 0 {
        crate::kind_ids::moved(db, "agent_queue", last)?;
    }
    Ok(())
}

/// Each thread's number, under the thread's ID, before core stops reading
/// its table.
pub(super) fn move_thread_numbers(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id,space_number,number FROM threads ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let mut thread = Map::from_iter([
            ("id".to_owned(), Value::from(id)),
            ("number".to_owned(), Value::from(row.get::<_, i64>(2)?)),
        ]);
        if let Some(space) = row.get::<_, Option<i64>>(1)? {
            thread.insert("space_number".to_owned(), Value::from(space));
        }
        put_moved(db, "threads", &Key::new(id.to_string()), None, &thread)?;
    }
    let last: Option<i64> = db
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name='threads'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(last) = last.filter(|last| *last > 0) {
        crate::kind_ids::moved(db, "threads", last)?;
    }
    Ok(())
}

/// Each number a request holds, before its table goes.
pub(super) fn move_number_holds(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT request_id,repository_id,number FROM space_number_holds")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let request: String = row.get(0)?;
        let hold = Map::from_iter([
            ("request_id".to_owned(), Value::from(request.as_str())),
            (
                "repository_id".to_owned(),
                Value::from(row.get::<_, String>(1)?),
            ),
            ("number".to_owned(), Value::from(row.get::<_, i64>(2)?)),
        ]);
        put_moved(db, "space_number_holds", &Key::new(request), None, &hold)?;
    }
    Ok(())
}
