//! The step of migration 9. Agents' edits move from `space_changes` into
//! the change log in order. The edits one tool call recorded, which share
//! their space, execution and time and follow each other in number, become
//! one edit entry with its index row; a thread other than the entry's
//! starts another, so an entry is recorded for at most one, and so do
//! lines that would make the entry too large for the log. Each edit
//! keeps the author and thread it has now as those it was recorded with,
//! and one that following moved keeps where it went in a state record. A
//! post's pointer at an edit names its entry and number. History older
//! than the resume window is packed into blocks.
use std::collections::HashMap;

use anyhow::{Context, Result};
use rusqlite::{Connection, params, types::Type};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_store::log::{self, Change, NewEntry, Sequence};

pub(super) fn move_edits(db: &Connection) -> Result<()> {
    log::migrating::prepare(db)?;
    let mut moved = HashMap::new();
    for group in groups(rows(db)?, ENTRY_BYTES) {
        let sequence = append(db, &group)?;
        for row in &group {
            moved.insert(row.id, (sequence, row.number));
        }
    }
    point_posts(db, &moved)?;
    log::migrating::pack(db, UnixTime::now())
}

/// An edit as `space_changes` kept it.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: i64,
    space: SpaceId,
    number: u32,
    repository: RepositoryId,
    author: String,
    kind: String,
    thread: Option<i64>,
    lines: Option<(u32, u32)>,
    latest_lines: Option<(u32, u32)>,
    state: String,
    removed: Vec<String>,
    added: Vec<String>,
    record: Kept,
}

/// What an edit's record held as version 8 wrote it, but the space's
/// name and the line counts, which the entry no longer copies.
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Kept {
    made_at: i64,
    #[serde(default)]
    turn: Option<i64>,
    #[serde(default)]
    execution: Option<String>,
    #[serde(default)]
    commit: Option<String>,
    path: String,
    #[serde(default)]
    blob: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    before: u32,
    latest_path: String,
    #[serde(default)]
    latest_blob: Option<String>,
}

fn rows(db: &Connection) -> Result<Vec<Row>> {
    let mut statement = db.prepare(
        "SELECT id,space_id,number,repository_id,author,kind,thread_id,start,end,latest_start,
                latest_end,state,removed,added,record
            FROM space_changes ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(Row {
            id: row.get(0)?,
            space: row.get(1)?,
            number: row.get(2)?,
            repository: row.get(3)?,
            author: row.get(4)?,
            kind: row.get(5)?,
            thread: row.get(6)?,
            lines: pair(row, 7)?,
            latest_lines: pair(row, 9)?,
            state: row.get(11)?,
            removed: json(row, 12)?,
            added: json(row, 13)?,
            record: json(row, 14)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The lines whose start and end the columns `first` and the one after it
/// of `row` hold, when it has them.
fn pair(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Option<(u32, u32)>> {
    Ok(match (row.get(first)?, row.get(first + 1)?) {
        (Some(start), Some(end)) => Some((start, end)),
        _ => None,
    })
}

/// The value the JSON of the column `index` of `row` holds.
fn json<T: DeserializeOwned>(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(index, Type::Text, error.into()))
}

/// The most bytes an entry's edits encode to, as [`bytes`] bounds them: a
/// quarter of what a log body may hold, as the edits' own records take it.
const ENTRY_BYTES: usize = 16 << 20;

/// The most bytes MessagePack spends on an edit beside its path and
/// lines, and on a line beside its text, as the edits' records count them.
const EDIT_OVERHEAD: usize = 256;
const LINE_OVERHEAD: usize = 5;

/// `rows`, in order, as the entries they make: each run of the edits of
/// one tool call, which a thread other than its own ends, as is one that
/// would encode to more than `most` bytes.
fn groups(rows: Vec<Row>, most: usize) -> Vec<Vec<Row>> {
    let mut groups: Vec<(Vec<Row>, usize)> = Vec::new();
    for row in rows {
        let bytes = bytes(&row);
        match groups.last_mut() {
            Some((group, held)) if joins(group, &row) && *held + bytes <= most => {
                group.push(row);
                *held += bytes;
            }
            _ => groups.push((vec![row], bytes)),
        }
    }
    groups.into_iter().map(|(group, _)| group).collect()
}

/// The most bytes the edit `row` encodes to in its entry.
fn bytes(row: &Row) -> usize {
    let lines = row.removed.iter().chain(&row.added);
    let lines: usize = lines.map(|line| LINE_OVERHEAD + line.len()).sum();
    EDIT_OVERHEAD + row.record.path.len() + lines
}

/// Whether `row` was recorded by the tool call of `group`, and for no
/// thread other than the group's.
fn joins(group: &[Row], row: &Row) -> bool {
    let Some(last) = group.last() else {
        return false;
    };
    let thread = group.iter().find_map(|row| row.thread);
    call(last) == call(row)
        && last.number + 1 == row.number
        && (row.thread.is_none() || thread.is_none() || row.thread == thread)
}

/// What tells the tool call that recorded `row` from another.
fn call(row: &Row) -> (&SpaceId, i64, &Option<String>, Option<i64>, &Option<String>) {
    let kept = &row.record;
    (
        &row.space,
        kept.made_at,
        &kept.execution,
        kept.turn,
        &kept.commit,
    )
}

/// Append `group` as one edit entry, with its index row and the state
/// records of the edits following moved; the entry's sequence number.
fn append(db: &Connection, group: &[Row]) -> Result<Sequence> {
    let first = &group[0];
    let thread = group.iter().find_map(|row| row.thread);
    let every = thread.filter(|thread| group.iter().all(|row| row.thread == Some(*thread)));
    let body = body(group);
    let sequence = log::migrating::append(
        db,
        &NewEntry {
            at: UnixTime::from_seconds(first.record.made_at),
            space: Some(&first.space),
            thread: every,
            change: Change::Edit(&body),
        },
    )?;
    index(db, sequence, group, thread)?;
    keep_moved_states(db, group)?;
    Ok(sequence)
}

/// Index the entry `sequence` of `group`, recorded for `thread`, with
/// the file versions its edits made.
fn index(db: &Connection, sequence: Sequence, group: &[Row], thread: Option<i64>) -> Result<()> {
    let first = &group[0];
    let last = group.last().map_or(first.number, |row| row.number);
    db.execute(
        "INSERT INTO edit_entries(sequence,space_id,repository_id,first,last,thread_id,made_at,
                record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            sequence,
            first.space,
            first.repository,
            first.number,
            last,
            thread,
            first.record.made_at,
            index_record(group).to_string()
        ],
    )?;
    Ok(())
}

/// The record of the index row of `group`: the file versions its edits
/// made, each once, in order.
fn index_record(group: &[Row]) -> Value {
    let mut blobs: Vec<&String> = Vec::new();
    for blob in group.iter().filter_map(|row| row.record.blob.as_ref()) {
        if !blobs.contains(&blob) {
            blobs.push(blob);
        }
    }
    let mut record = Map::new();
    if !blobs.is_empty() {
        record.insert("blobs".into(), json!(blobs));
    }
    Value::Object(record)
}

/// Write the state record of each edit of `group` that following moved.
fn keep_moved_states(db: &Connection, group: &[Row]) -> Result<()> {
    for row in group {
        if let Some(state) = moved_state(row) {
            db.execute(
                "INSERT INTO edit_states(space_id,number,thread_id,record) VALUES (?1,?2,?3,?4)",
                params![row.space, row.number, row.thread, state.to_string()],
            )?;
        }
    }
    Ok(())
}

/// The body of the entry of `group`: the call once, then each file.
fn body(group: &[Row]) -> Value {
    let kept = &group[0].record;
    let mut body = Map::new();
    insert_some(&mut body, "turn", kept.turn.map(Value::from));
    insert_some(
        &mut body,
        "execution",
        kept.execution.clone().map(Value::from),
    );
    insert_some(&mut body, "commit", kept.commit.clone().map(Value::from));
    let mut files: Vec<(&Row, Vec<Value>)> = Vec::new();
    for row in group {
        match files.last_mut() {
            Some((file, edits)) if same_file(file, row) => edits.push(edit(row)),
            _ => files.push((row, vec![edit(row)])),
        }
    }
    let files = (files.into_iter()).map(|(row, edits)| {
        let mut file = Map::new();
        file.insert("path".into(), row.record.path.clone().into());
        file.insert("kind".into(), row.kind.clone().into());
        insert_some(&mut file, "size", row.record.size.map(Value::from));
        insert_some(&mut file, "blob", row.record.blob.clone().map(Value::from));
        file.insert("edits".into(), edits.into());
        Value::Object(file)
    });
    body.insert("files".into(), files.collect::<Vec<_>>().into());
    Value::Object(body)
}

/// Whether `row` changed the file `file` did, to the same version.
fn same_file(file: &Row, row: &Row) -> bool {
    version(file) == version(row)
}

/// The file `row` changed and the version it made.
fn version(row: &Row) -> (&String, &String, &Option<String>, Option<u64>) {
    (
        &row.record.path,
        &row.kind,
        &row.record.blob,
        row.record.size,
    )
}

/// An edit of an entry's file, as `row` recorded it.
fn edit(row: &Row) -> Value {
    let mut edit = Map::new();
    edit.insert("number".into(), row.number.into());
    edit.insert("author".into(), row.author.clone().into());
    insert_some(&mut edit, "thread", row.thread.map(Value::from));
    if let Some((start, end)) = row.lines {
        let mut hunk = Map::new();
        hunk.insert("before".into(), row.record.before.into());
        hunk.insert("lines".into(), json!({"start": start, "end": end}));
        if !row.removed.is_empty() {
            hunk.insert("removed".into(), row.removed.clone().into());
        }
        if !row.added.is_empty() {
            hunk.insert("added".into(), row.added.clone().into());
        }
        edit.insert("hunk".into(), Value::Object(hunk));
    }
    Value::Object(edit)
}

/// The state record of the edit `row`, when following moved it from
/// where it was recorded.
fn moved_state(row: &Row) -> Option<Value> {
    let kept = &row.record;
    let moved = kept.latest_path != kept.path
        || kept.latest_blob != kept.blob
        || row.latest_lines != row.lines
        || row.state != "unchanged";
    if !moved {
        return None;
    }
    let mut latest = Map::new();
    latest.insert("path".into(), kept.latest_path.clone().into());
    if let Some((start, end)) = row.latest_lines {
        latest.insert("lines".into(), json!({"start": start, "end": end}));
    }
    insert_some(
        &mut latest,
        "blob",
        kept.latest_blob.clone().map(Value::from),
    );
    Some(json!({"author": row.author, "latest": latest, "state": row.state}))
}

fn insert_some(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        map.insert(key.into(), value);
    }
}

/// Point each post that pointed at an edit at its entry and number, as
/// `moved` gives them by the edit's old ID.
fn point_posts(db: &Connection, moved: &HashMap<i64, (Sequence, u32)>) -> Result<()> {
    let mut statement = db.prepare("SELECT post_id,change_id FROM thread_post_changes")?;
    let pointers = statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)))?;
    for pointer in pointers {
        let (post, change): (i64, i64) = pointer?;
        let (sequence, number) = moved
            .get(&change)
            .with_context(|| format!("post {post} points at no edit {change}"))?;
        db.execute(
            "INSERT INTO thread_post_edits(post_id,sequence,number) VALUES (?1,?2,?3)",
            params![post, sequence, number],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
