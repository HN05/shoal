use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, Row};
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kind_ids};

use super::moved::{self, Fields, column, put, record};

/// Append a record for each row of the tables the migration drops, and the
/// sequences that number posts and code references from where their tables
/// left off.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_threads(db)?;
    move_posts(db)?;
    move_holders(db)?;
    move_links(db)?;
    move_switches(db)?;
    move_post_files(db)?;
    move_code(db)?;
    move_sequence(db, "thread_posts")?;
    move_sequence(db, "thread_code")
}

/// The key of the record numbered `id`.
fn numbered(id: i64) -> Key {
    Key::new(format!("{id:020}"))
}

/// Set `name` of `fields` to true when column `at` of `row` holds 1.
fn flag(fields: &mut Fields, name: &str, row: &Row<'_>, at: usize) -> Result<()> {
    if row.get::<_, bool>(at)? {
        fields.insert(name.to_owned(), Value::Bool(true));
    }
    Ok(())
}

fn move_threads(db: &Connection) -> Result<()> {
    let sql = "SELECT id,space_id,opener,opener_id,holder_id,held,severity,review_id,outcome,
            resolved_by,resolved_at,outcome_details,record
        FROM thread_states";
    moved::each(db, "thread_states", sql, |row| {
        let (id, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut fields = record(row, 12)?;
        let resolver = fields.remove("resolver_id");
        for (name, at) in [
            ("id", 0),
            ("space_id", 1),
            ("opener", 2),
            ("opener_id", 3),
            ("holder_id", 4),
            ("severity", 6),
            ("review_id", 7),
        ] {
            put(&mut fields, name, row, at)?;
        }
        flag(&mut fields, "held", row, 5)?;
        if let Some(outcome) = column(row, 8)? {
            let mut resolution = json!({
                "outcome": outcome,
                "by": column(row, 9)?,
                "resolved_at": column(row, 10)?,
            });
            let details = record(row, 11)?;
            if !details.is_empty() {
                resolution["details"] = Value::Object(details);
            }
            if let Some(resolver) = resolver {
                resolution["resolver_id"] = resolver;
            }
            fields.insert("resolution".into(), resolution);
        }
        Ok((numbered(id), Some(SpaceId::from(space)), fields))
    })
}

fn move_posts(db: &Connection) -> Result<()> {
    let sql = "SELECT id,thread_id,side,sender,sender_id,in_chat,forwards,alert_id,ui,answer,record
        FROM thread_posts";
    moved::each(db, "thread_posts", sql, |row| {
        let id: i64 = row.get(0)?;
        let mut fields = record(row, 10)?;
        for (name, at) in [
            ("id", 0),
            ("thread_id", 1),
            ("side", 2),
            ("sender", 3),
            ("sender_id", 4),
            ("alert_id", 7),
        ] {
            put(&mut fields, name, row, at)?;
        }
        flag(&mut fields, "in_chat", row, 5)?;
        flag(&mut fields, "forwards", row, 6)?;
        for (name, at) in [("ui", 8), ("answer", 9)] {
            if let Some(text) = row.get::<_, Option<String>>(at)? {
                fields.insert(name.into(), serde_json::from_str(&text)?);
            }
        }
        Ok((numbered(id), None, fields))
    })
}

fn move_holders(db: &Connection) -> Result<()> {
    let sql = "SELECT thread_id,space_id FROM thread_holders";
    moved::each(db, "thread_holders", sql, |row| {
        let (thread, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut fields = Fields::new();
        put(&mut fields, "thread_id", row, 0)?;
        put(&mut fields, "space_id", row, 1)?;
        Ok((Key::of(&[&thread.to_string(), &space]), None, fields))
    })
}

fn move_links(db: &Connection) -> Result<()> {
    let sql = "SELECT space_id,thread_id FROM thread_links";
    moved::each(db, "thread_links", sql, |row| {
        let (space, thread): (String, i64) = (row.get(0)?, row.get(1)?);
        let mut fields = Fields::new();
        put(&mut fields, "space_id", row, 0)?;
        put(&mut fields, "thread_id", row, 1)?;
        let key = Key::of(&[&space, &thread.to_string()]);
        Ok((key, Some(SpaceId::from(space)), fields))
    })
}

fn move_switches(db: &Connection) -> Result<()> {
    let sql = "SELECT space_id,thread_id FROM space_current_thread";
    moved::each(db, "space_current_thread", sql, |row| {
        let space: String = row.get(0)?;
        let mut fields = Fields::new();
        put(&mut fields, "space_id", row, 0)?;
        put(&mut fields, "thread_id", row, 1)?;
        Ok((Key::new(space.as_str()), Some(SpaceId::from(space)), fields))
    })
}

fn move_post_files(db: &Connection) -> Result<()> {
    let sql = "SELECT post_id,position,file_id FROM thread_post_files";
    moved::each(db, "thread_post_files", sql, |row| {
        let (post, position): (i64, u32) = (row.get(0)?, row.get(1)?);
        let mut fields = Fields::new();
        put(&mut fields, "post_id", row, 0)?;
        put(&mut fields, "position", row, 1)?;
        put(&mut fields, "file_id", row, 2)?;
        let key = Key::of(&[&post.to_string(), &format!("{position:010}")]);
        Ok((key, None, fields))
    })
}

fn move_code(db: &Connection) -> Result<()> {
    let sql = "SELECT id,post_id,space_id,repository_id,start,end,latest_start,latest_end,state,
            record
        FROM thread_code";
    moved::each(db, "thread_code", sql, |row| {
        let (id, space): (i64, String) = (row.get(0)?, row.get(2)?);
        let mut fields = record(row, 9)?;
        for (name, at) in [
            ("id", 0),
            ("post_id", 1),
            ("space_id", 2),
            ("repository_id", 3),
            ("state", 8),
        ] {
            put(&mut fields, name, row, at)?;
        }
        for (name, start) in [("lines", 4), ("latest_lines", 6)] {
            if let (Some(first), Some(last)) = (column(row, start)?, column(row, start + 1)?) {
                fields.insert(name.into(), json!({"start": first, "end": last}));
            }
        }
        Ok((numbered(id), Some(SpaceId::from(space)), fields))
    })
}

/// The sequence of the kind that numbers `table`'s rows, from the last
/// number its rows took.
fn move_sequence(db: &Connection, table: &str) -> Result<()> {
    let last: Option<i64> = db
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name=?1",
            [table],
            |row| row.get(0),
        )
        .optional()?;
    let Some(last) = last.filter(|last| *last > 0) else {
        return Ok(());
    };
    kind_ids::moved(db, table, last)
}
