use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::Key;

use super::moved::{self, put, record};

/// Append a record for each row of the tables the migration drops.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    move_scopes(db)?;
    move_numberings(db)?;
    move_bases(db)?;
    move_commands(db)?;
    move_edit_reports(db)
}

fn move_scopes(db: &Connection) -> Result<()> {
    let sql = "SELECT token,space_id,record FROM space_scopes";
    moved::each(db, "space_scopes", sql, |row| {
        let (token, space): (ScopeToken, String) = (row.get(0)?, row.get(1)?);
        let mut fields = record(row, 2)?;
        if fields.get("agent") == Some(&Value::Bool(false)) {
            fields.remove("agent");
        }
        put(&mut fields, "token", row, 0)?;
        put(&mut fields, "space_id", row, 1)?;
        Ok((Key::new(token.digest()), Some(SpaceId::from(space)), fields))
    })
}

fn move_numberings(db: &Connection) -> Result<()> {
    let sql = "SELECT space_id,record FROM space_change_numbers";
    moved::each(db, "space_change_numbers", sql, |row| {
        let space: String = row.get(0)?;
        let mut fields = record(row, 1)?;
        put(&mut fields, "space_id", row, 0)?;
        Ok((Key::new(space.as_str()), Some(SpaceId::from(space)), fields))
    })
}

fn move_bases(db: &Connection) -> Result<()> {
    let sql = "SELECT space_id,record FROM space_change_bases";
    moved::each(db, "space_change_bases", sql, |row| {
        let space: String = row.get(0)?;
        let mut fields = record(row, 1)?;
        put(&mut fields, "space_id", row, 0)?;
        Ok((Key::new(space.as_str()), Some(SpaceId::from(space)), fields))
    })
}

fn move_commands(db: &Connection) -> Result<()> {
    let sql = "SELECT space_id,call,record FROM space_change_commands";
    moved::each(db, "space_change_commands", sql, |row| {
        let (space, call): (String, String) = (row.get(0)?, row.get(1)?);
        let mut fields = record(row, 2)?;
        put(&mut fields, "space_id", row, 0)?;
        put(&mut fields, "call", row, 1)?;
        let key = Key::of(&[&space, &call]);
        Ok((key, Some(SpaceId::from(space)), fields))
    })
}

fn move_edit_reports(db: &Connection) -> Result<()> {
    let sql = "SELECT space_id,path,record FROM space_edit_reports";
    moved::each(db, "space_edit_reports", sql, |row| {
        let (space, path): (String, String) = (row.get(0)?, row.get(1)?);
        let mut fields = record(row, 2)?;
        put(&mut fields, "space_id", row, 0)?;
        put(&mut fields, "path", row, 1)?;
        let key = Key::of(&[&space, &path]);
        Ok((key, Some(SpaceId::from(space)), fields))
    })
}
