//! The preparation of migration 362. The chat row a conversion to a
//! workspace keeps holds typed values: its narrowing as an object rather
//! than the column's JSON text, its completion's record as an object with
//! the cleanup error beside it, and none of the columns no restore reads.
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};
use serde_json::{Map, Value};

/// The columns of the chat's space it kept that nothing reads back.
const UNREAD: &[&str] = &["repository_id", "name", "number"];

/// The fields it kept as null that it now leaves out.
const OPTIONAL: &[&str] = &["scope_token", "within_id", "root_dir", "narrowing"];

pub(super) fn type_chat_rows(db: &Connection) -> Result<()> {
    for (id, text) in records(db)? {
        let Ok(Value::Object(mut record)) = serde_json::from_str(&text) else {
            bail!("space_conversions row {id} holds no JSON object");
        };
        let Some(Value::Object(chat)) = record.remove("chat") else {
            bail!("space_conversions row {id} keeps no chat");
        };
        let chat = typed(chat).with_context(|| format!("space_conversions row {id}'s chat"))?;
        record.insert("chat".into(), Value::Object(chat));
        db.execute(
            "UPDATE space_conversions SET record=?2 WHERE space_id=?1",
            params![id, Value::Object(record).to_string()],
        )?;
    }
    Ok(())
}

/// The space ID and record of each conversion to a workspace.
fn records(db: &Connection) -> Result<Vec<(String, String)>> {
    let mut reading =
        db.prepare("SELECT space_id,record FROM space_conversions WHERE target='workspace'")?;
    let rows = reading.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn typed(mut chat: Map<String, Value>) -> Result<Map<String, Value>> {
    for field in UNREAD {
        chat.remove(*field);
    }
    if let Some(Value::String(narrowing)) = chat.get("narrowing") {
        let narrowing: Value = serde_json::from_str(narrowing).context("read its narrowing")?;
        chat.insert("narrowing".into(), narrowing);
    }
    chat.retain(|field, value| !(OPTIONAL.contains(&field.as_str()) && value.is_null()));
    if let Some(completion) = chat.remove("space_completion") {
        chat.insert("space_completion".into(), completion_of(completion)?);
    }
    Ok(chat)
}

/// The kept completion, whose record was the JSON text of the completion
/// with its error.
fn completion_of(kept: Value) -> Result<Value> {
    let Value::Object(mut kept) = kept else {
        bail!("its completion is no object");
    };
    let Some(Value::String(text)) = kept.remove("record") else {
        bail!("its completion keeps no record");
    };
    let Value::Object(mut record) = serde_json::from_str(&text).context("read its completion")?
    else {
        bail!("its completion's record is no object");
    };
    match record.remove("error") {
        None | Some(Value::Null) => {}
        Some(error) => {
            kept.insert("error".into(), error);
        }
    }
    kept.insert("record".into(), Value::Object(record));
    Ok(Value::Object(kept))
}
