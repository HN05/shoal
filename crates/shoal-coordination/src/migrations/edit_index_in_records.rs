use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Key;

use super::moved::{self, put, record};

/// Append a record for each row of the tables the migration drops.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_entries(db)?;
    move_states(db)?;
    move_pointers(db)
}

fn move_entries(db: &Connection) -> Result<()> {
    let sql = "SELECT sequence,space_id,repository_id,first,last,thread_id,made_at,record
        FROM edit_entries";
    moved::each(db, "edit_entries", sql, |row| {
        let (sequence, space): (i64, String) = (row.get(0)?, row.get(1)?);
        let mut fields = record(row, 7)?;
        for (name, at) in [
            ("sequence", 0),
            ("space_id", 1),
            ("repository_id", 2),
            ("first", 3),
            ("last", 4),
            ("thread_id", 5),
            ("made_at", 6),
        ] {
            put(&mut fields, name, row, at)?;
        }
        let key = Key::new(format!("{sequence:020}"));
        Ok((key, Some(SpaceId::from(space)), fields))
    })
}

fn move_states(db: &Connection) -> Result<()> {
    let sql = "SELECT space_id,number,thread_id,record FROM edit_states";
    moved::each(db, "edit_states", sql, |row| {
        let (space, number): (String, u32) = (row.get(0)?, row.get(1)?);
        let mut fields = record(row, 3)?;
        put(&mut fields, "space_id", row, 0)?;
        put(&mut fields, "number", row, 1)?;
        put(&mut fields, "thread_id", row, 2)?;
        let key = Key::of(&[&space, &number.to_string()]);
        Ok((key, Some(SpaceId::from(space)), fields))
    })
}

fn move_pointers(db: &Connection) -> Result<()> {
    let sql = "SELECT post_id,sequence,number FROM thread_post_edits";
    moved::each(db, "thread_post_edits", sql, |row| {
        let (post, sequence, number): (i64, i64, u32) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let mut fields = moved::Fields::new();
        put(&mut fields, "post_id", row, 0)?;
        put(&mut fields, "sequence", row, 1)?;
        put(&mut fields, "number", row, 2)?;
        let parts = [post.to_string(), sequence.to_string(), number.to_string()];
        let key = Key::of(&[&parts[0], &parts[1], &parts[2]]);
        Ok((key, None, fields))
    })
}
