//! The rows of edits and their numbering.
use shoal_store::Write;
use shoal_store::records::Json;
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    code::{CodeAt, CodeState, Lines},
    edits::{Counted, Edit, EditAuthor, EditDiff, EditEntry, EditKind, Hunk},
    item_numbers::ItemNumber,
    space_names::SpaceName,
    threads::ThreadSpace,
};
use shoal_refs::CommitId;

use crate::daemon::Records;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// The lines an edit removed or added, as its row keeps them.
    LinesRecord(Vec<String>) in space_changes.removed, space_changes.added;
    schema = crate::SCHEMA;
    samples = vec![vec!["fn old() {}".into(), String::new()], Vec::new()];
}

/// An edit to record: who made it, the file and its hunk, or its kind
/// and size for a file without hunks, and the version it produced.
#[derive(Debug, Clone)]
pub(super) struct NewEdit {
    pub author: EditAuthor,
    pub kind: EditKind,
    pub path: String,
    pub hunk: Option<Hunk>,
    pub blob: Option<String>,
    pub size: Option<u64>,
}

/// The space, and HEAD of its worktree, edits are recorded in.
#[derive(Debug, Clone)]
pub(super) struct Made {
    pub space_id: SpaceId,
    pub space_name: SpaceName,
    pub repository_id: RepositoryId,
    pub commit: Option<CommitId>,
    pub at: UnixTime,
}

shoal_store::stored_record! {
    /// What an edit's row keeps beside the columns its constraints name.
    EditRecord(StoredEdit) in space_changes.record;
    schema = crate::SCHEMA;
    samples = tests::records();
}

/// What an edit's record holds: where and when it was made, the file
/// and versions it touched, and how many lines it removed and added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredEdit {
    pub space_name: SpaceName,
    pub made_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Where the hunk's lines start in the version before it.
    pub before: u32,
    pub added: u32,
    pub removed: u32,
    pub latest_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_blob: Option<String>,
}

pub(super) const CHANGES: &str = "SELECT c.id,c.number,c.space_id,s.record AS space_record,
        s.number AS space_number,c.author,c.kind,t.space_number AS thread_space,
        t.number AS thread_item,c.start,c.end,c.latest_start,c.latest_end,c.state,c.record,
        c.removed,c.added
    FROM space_changes c LEFT JOIN spaces s ON s.id=c.space_id
        LEFT JOIN threads t ON t.id=c.thread_id";

/// The column of the lines a hunk removed or added, none for an edit
/// without hunks.
fn lines_column(lines: Option<&Vec<String>>) -> Json<LinesRecord> {
    Json::new(lines.cloned().unwrap_or_default())
}

fn lines(row: &rusqlite::Row<'_>, start: &str, end: &str) -> rusqlite::Result<Option<Lines>> {
    Ok(match (row.get(start)?, row.get(end)?) {
        (Some(start), Some(end)) => Some(Lines { start, end }),
        _ => None,
    })
}

/// The record of the edit `row` holds.
fn stored(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredEdit> {
    Ok(row.get::<_, Json<EditRecord>>("record")?.into_inner())
}

/// The space an edit was made in: its name now while this machine has
/// it, else the one it had then.
fn made_in(row: &rusqlite::Row<'_>, recorded: SpaceName) -> rusqlite::Result<ThreadSpace> {
    Ok(ThreadSpace {
        id: row.get("space_id")?,
        name: Some(
            shoal_store::space_records::name_if_any(row, "space_record")?.unwrap_or(recorded),
        ),
        number: row.get("space_number")?,
    })
}

pub fn edit(row: &rusqlite::Row<'_>) -> rusqlite::Result<Edit> {
    let thread = match (row.get("thread_space")?, row.get("thread_item")?) {
        (Some(space), Some(item)) => Some(ItemNumber { space, item }),
        _ => None,
    };
    let stored = stored(row)?;
    Ok(Edit {
        number: row.get("number")?,
        space: made_in(row, stored.space_name)?,
        author: row.get("author")?,
        kind: row.get("kind")?,
        made_at: stored.made_at,
        turn: stored.turn,
        execution: stored.execution,
        thread,
        commit: stored.commit,
        original: CodeAt {
            path: stored.path,
            lines: lines(row, "start", "end")?,
            blob: stored.blob,
        },
        latest: CodeAt {
            path: stored.latest_path,
            lines: lines(row, "latest_start", "latest_end")?,
            blob: stored.latest_blob,
        },
        state: row.get("state")?,
        added: stored.added,
        removed: stored.removed,
        size: stored.size,
    })
}

pub(super) fn diff(row: &rusqlite::Row<'_>) -> rusqlite::Result<EditDiff> {
    Ok(EditDiff {
        before: stored(row)?.before,
        edit: edit(row)?,
        removed_lines: row.get::<_, Json<LinesRecord>>("removed")?.into_inner(),
        added_lines: row.get::<_, Json<LinesRecord>>("added")?.into_inner(),
        cut: false,
    })
}

/// The edits `filter` keeps, with `params`, in the order they were made.
pub fn query<T>(
    db: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
    map: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(db
        .prepare(&format!("{CHANGES} {filter} ORDER BY c.id"))?
        .query_map(params, map)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Record `edits`, made in `made`, each under the next number of its
/// space, with the turn its agent is in, an agent's or mixed one for the
/// thread the agent works for; the edits as recorded.
pub(super) fn insert(
    tx: &Write<'_>,
    outside: &dyn Records,
    made: &Made,
    edits: &[NewEdit],
) -> Result<Vec<Edit>> {
    let (turn, execution) = outside.turns().agent_turn(tx, &made.space_id)?;
    let thread = current_thread(tx, &made.space_id)?;
    let mut ids = Vec::new();
    for new in edits {
        let number = next_number(tx, &made.space_id)?;
        let for_thread = (new.author != EditAuthor::Others)
            .then_some(thread)
            .flatten();
        let hunk = new.hunk.as_ref();
        let (start, end) = hunk.map(|hunk| (hunk.lines.start, hunk.lines.end)).unzip();
        let record = StoredEdit {
            space_name: made.space_name.clone(),
            made_at: made.at,
            turn,
            execution: execution.clone(),
            commit: made.commit.clone(),
            path: new.path.clone(),
            blob: new.blob.clone(),
            size: new.size,
            before: hunk.map_or(0, |hunk| hunk.before),
            added: hunk.map_or(0, |hunk| hunk.added.len() as u32),
            removed: hunk.map_or(0, |hunk| hunk.removed.len() as u32),
            latest_path: new.path.clone(),
            latest_blob: new.blob.clone(),
        };
        tx.execute(
            "INSERT INTO space_changes(space_id,number,repository_id,author,kind,thread_id,start,
                    end,latest_start,latest_end,state,removed,added,record)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?7,?8,?9,?10,?11,?12)",
            params![
                made.space_id,
                number,
                made.repository_id,
                new.author,
                new.kind,
                for_thread,
                start,
                end,
                CodeState::Unchanged,
                lines_column(hunk.map(|hunk| &hunk.removed)),
                lines_column(hunk.map(|hunk| &hunk.added)),
                Json::<EditRecord>::new(record),
            ],
        )?;
        ids.push(tx.last_insert_rowid());
    }
    query(
        tx,
        "WHERE c.id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
        edit,
    )
}

shoal_store::stored_record! {
    /// The last number a space's edits took.
    NumberingRecord(StoredNumbering) in space_change_numbers.record;
    schema = crate::SCHEMA;
    samples = vec![StoredNumbering { last: 12 }];
}

/// What a space's edit numbering keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredNumbering {
    last: u32,
}

/// The next number of the space `space`'s edits, which no edit took.
fn next_number(tx: &Write<'_>, space: &SpaceId) -> Result<u32> {
    let last = tx
        .query_row(
            "SELECT record FROM space_change_numbers WHERE space_id=?1",
            [space],
            |row| row.get::<_, Json<NumberingRecord>>(0),
        )
        .optional()?;
    let next = last.map_or(1, |last| last.into_inner().last + 1);
    tx.execute(
        "INSERT OR REPLACE INTO space_change_numbers(space_id,record) VALUES (?1,?2)",
        params![
            space,
            Json::<NumberingRecord>::new(StoredNumbering { last: next })
        ],
    )?;
    Ok(next)
}

/// The thread the space `space`'s agent works for now.
pub fn current_thread(db: &Connection, space: &SpaceId) -> Result<Option<i64>> {
    Ok(db
        .query_row(
            "SELECT thread_id FROM space_current_thread WHERE space_id=?1",
            [space],
            |row| row.get(0),
        )
        .optional()?)
}

/// How many of a space's latest edits a listing of it returns.
const LATEST: u32 = 200;

/// The latest edits of the space `space`, oldest first.
pub(super) fn latest<T>(
    db: &Connection,
    space: &SpaceId,
    map: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    query(
        db,
        "WHERE c.id IN (SELECT id FROM space_changes WHERE space_id=?1 ORDER BY id DESC LIMIT ?2)",
        params![space, LATEST],
        map,
    )
}

/// The edits of the thread `thread`, made at `since` or later.
pub(super) fn of_thread<T>(
    db: &Connection,
    thread: i64,
    since: Option<UnixTime>,
    map: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let made = made_at(db, "WHERE thread_id=?1", [thread])?;
    let ids = match since {
        Some(since) => made_since(made, since),
        None => made.into_iter().map(|(id, _)| id).collect(),
    };
    query(
        db,
        "WHERE c.id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&ids)?],
        map,
    )
}

/// When each edit `filter` keeps, with `params`, was made, by its ID.
fn made_at(
    db: &Connection,
    filter: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<(i64, UnixTime)>> {
    Ok(db
        .prepare(&format!("SELECT id,record FROM space_changes {filter}"))?
        .query_map(params, |row| Ok((row.get(0)?, stored(row)?.made_at)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The IDs of the edits of `made` made at `since` or later.
fn made_since(made: Vec<(i64, UnixTime)>, since: UnixTime) -> Vec<i64> {
    (made.into_iter())
        .filter_map(|(id, at)| (at >= since).then_some(id))
        .collect()
}

/// The IDs of the edits of `made` made before `before`.
fn made_before(made: Vec<(i64, UnixTime)>, before: UnixTime) -> Vec<i64> {
    (made.into_iter())
        .filter_map(|(id, at)| (at < before).then_some(id))
        .collect()
}

/// What edit entries count of an edit, without its lines.
const COUNTED: &str = "SELECT c.thread_id,c.number,c.space_id,s.record AS space_record,
        s.number AS space_number,c.kind,c.record
    FROM space_changes c LEFT JOIN spaces s ON s.id=c.space_id";

fn counted(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, Counted)> {
    let stored = stored(row)?;
    let counted = Counted {
        number: row.get("number")?,
        space: made_in(row, stored.space_name)?,
        kind: row.get("kind")?,
        made_at: stored.made_at,
        turn: stored.turn,
        execution: stored.execution,
        path: stored.latest_path,
        added: stored.added,
        removed: stored.removed,
    };
    Ok((row.get("thread_id")?, counted))
}

/// The edit entries of each of the threads `threads` that has edits,
/// split where one of its posts, made at the times `posts` gives by
/// thread, falls inside a turn.
pub fn entries(
    db: &Connection,
    threads: &[i64],
    posts: &HashMap<i64, Vec<UnixTime>>,
) -> Result<HashMap<i64, Vec<EditEntry>>> {
    let found = db
        .prepare(&format!(
            "{COUNTED} WHERE c.thread_id IN (SELECT value FROM json_each(?1)) ORDER BY c.id"
        ))?
        .query_map([serde_json::to_string(threads)?], counted)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by_thread: HashMap<i64, Vec<Counted>> = HashMap::new();
    for (thread, edit) in found {
        by_thread.entry(thread).or_default().push(edit);
    }
    Ok((by_thread.into_iter())
        .map(|(thread, edits)| {
            let times = posts.get(&thread).map_or(&[][..], Vec::as_slice);
            (thread, shoal_protocol::edits::entries(edits, times))
        })
        .collect())
}

/// The edits whose IDs are `ids`.
pub(super) fn of_ids(db: &Connection, ids: &[i64]) -> Result<Vec<Edit>> {
    query(
        db,
        "WHERE c.id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(ids)?],
        edit,
    )
}

/// The ID of each edit `named` names by its space and number, and the
/// thread it is for, refusing one that does not exist.
pub(super) fn named(db: &Connection, named: &[(SpaceId, u32)]) -> Result<Vec<(i64, Option<i64>)>> {
    let mut found = Vec::new();
    for (space, number) in named {
        let row = db
            .query_row(
                "SELECT id,thread_id FROM space_changes WHERE space_id=?1 AND number=?2",
                params![space, number],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        found.push(row.ok_or_else(|| anyhow::anyhow!("no edit {number} in that space"))?);
    }
    Ok(found)
}

/// Record that the edits `ids` were made by `author`.
pub(super) fn set_author(tx: &Write<'_>, ids: &[i64], author: EditAuthor) -> Result<()> {
    tx.execute(
        "UPDATE space_changes SET author=?2 WHERE id IN (SELECT value FROM json_each(?1))",
        params![serde_json::to_string(ids)?, author],
    )?;
    Ok(())
}

/// Record that the edits `ids` are for the thread `thread`, or none.
pub(super) fn set_thread(tx: &Write<'_>, ids: &[i64], thread: Option<i64>) -> Result<()> {
    tx.execute(
        "UPDATE space_changes SET thread_id=?2 WHERE id IN (SELECT value FROM json_each(?1))",
        params![serde_json::to_string(ids)?, thread],
    )?;
    Ok(())
}

/// Record that the space `space`'s agent works for the thread `thread`,
/// or none.
pub(super) fn switch(tx: &Write<'_>, space: &SpaceId, thread: Option<i64>) -> Result<()> {
    match thread {
        Some(thread) => tx.execute(
            "INSERT INTO space_current_thread(space_id,thread_id) VALUES (?1,?2)
                ON CONFLICT(space_id) DO UPDATE SET thread_id=excluded.thread_id",
            params![space, thread],
        )?,
        None => tx.execute(
            "DELETE FROM space_current_thread WHERE space_id=?1",
            [space],
        )?,
    };
    Ok(())
}

/// Stop the spaces whose agents work for the thread `thread` doing so once
/// it is resolved, or once it is neither held nor opened by their space.
pub(crate) fn drop_stale_switches(tx: &Write<'_>, thread: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM space_current_thread WHERE thread_id=?1 AND EXISTS (
            SELECT 1 FROM thread_states t WHERE t.id=?1 AND (t.outcome IS NOT NULL
                OR (space_current_thread.space_id IS NOT t.holder_id
                    AND space_current_thread.space_id IS NOT t.space_id)))",
        [thread],
    )?;
    Ok(())
}

/// Record that the post `post` points at the edits `named` names.
pub fn point(tx: &Write<'_>, post: i64, named: &[(SpaceId, u32)]) -> Result<()> {
    for (id, _) in self::named(tx, named)? {
        tx.execute(
            "INSERT OR IGNORE INTO thread_post_changes(post_id,change_id) VALUES (?1,?2)",
            params![post, id],
        )?;
    }
    Ok(())
}

/// The edits each of the posts `posts` points at, by post, with their
/// lines up to a snippet's length.
pub fn of_posts(db: &Connection, posts: &[i64]) -> Result<HashMap<i64, Vec<EditDiff>>> {
    let pointed =
        |row: &rusqlite::Row<'_>| Ok((row.get::<_, i64>("post_id")?, diff(row)?.cut_to_snippet()));
    let joined = CHANGES.replace(
        "FROM space_changes c",
        ",p.post_id FROM thread_post_changes p JOIN space_changes c ON c.id=p.change_id",
    );
    let found = db
        .prepare(&format!(
            "{joined} WHERE p.post_id IN (SELECT value FROM json_each(?1)) ORDER BY c.id"
        ))?
        .query_map([serde_json::to_string(posts)?], pointed)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by_post: HashMap<i64, Vec<EditDiff>> = HashMap::new();
    for (post, diff) in found {
        by_post.entry(post).or_default().push(diff);
    }
    Ok(by_post)
}

/// Delete the edits of the repository `repository` made before `before`
/// that neither a thread nor a post keeps, as checkpoints expire.
pub fn expire(db: &Write<'_>, repository: &RepositoryId, before: UnixTime) -> Result<()> {
    let unkept = made_at(
        db,
        "WHERE repository_id=?1 AND thread_id IS NULL
            AND id NOT IN (SELECT change_id FROM thread_post_changes)",
        [repository],
    )?;
    db.execute(
        "DELETE FROM space_changes WHERE id IN (SELECT value FROM json_each(?1))",
        [serde_json::to_string(&made_before(unkept, before))?],
    )?;
    Ok(())
}

/// Delete the edits of the space `id` that neither a thread nor a post
/// keeps, and its numbering once it has no edit left, once this machine
/// keeps no record of the space.
pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM space_changes WHERE space_id=?1 AND thread_id IS NULL
            AND id NOT IN (SELECT change_id FROM thread_post_changes)",
        [id],
    )?;
    tx.execute(
        "DELETE FROM space_change_numbers WHERE space_id=?1
            AND NOT EXISTS (SELECT 1 FROM space_changes WHERE space_id=?1)",
        [id],
    )?;
    Ok(())
}

/// Move the lines of the edit `number` of the space `space` to `latest`
/// in `state`, unless they were followed from `from` meanwhile; whether
/// they moved.
pub(crate) fn follow(
    tx: &Write<'_>,
    space: &SpaceId,
    number: u32,
    from: &CodeAt,
    latest: &CodeAt,
    state: CodeState,
) -> Result<bool> {
    let recorded = tx
        .query_row(
            "SELECT id,record FROM space_changes WHERE space_id=?1 AND number=?2",
            params![space, number],
            |row| Ok((row.get::<_, i64>(0)?, stored(row)?)),
        )
        .optional()?;
    let Some((id, mut record)) = recorded else {
        return Ok(false);
    };
    if !crate::code::records::followed_from(&record.latest_path, record.latest_blob.as_ref(), from)
    {
        return Ok(false);
    }
    record.latest_path = latest.path.clone();
    record.latest_blob = latest.blob.clone();
    let (start, end) = latest.lines.map(|lines| (lines.start, lines.end)).unzip();
    tx.execute(
        "UPDATE space_changes SET latest_start=?2,latest_end=?3,state=?4,record=?5 WHERE id=?1",
        params![id, start, end, state, Json::<EditRecord>::new(record)],
    )?;
    Ok(true)
}

/// Every file version the edits of the space `space` keep.
pub(crate) fn kept_blobs(db: &Connection, space: &SpaceId) -> Result<Vec<String>> {
    let records = db
        .prepare("SELECT record FROM space_changes WHERE space_id=?1")?
        .query_map([space], stored)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((records.into_iter())
        .flat_map(|record| [record.blob, record.latest_blob])
        .flatten()
        .collect())
}

/// Record every edit of the space `space` as made at `at`, for the
/// tests of other crates that let edits expire.
#[cfg(feature = "test-support")]
pub fn backdate(tx: &Write<'_>, space: &SpaceId, at: UnixTime) -> Result<()> {
    let records = tx
        .prepare("SELECT id,record FROM space_changes WHERE space_id=?1")?
        .query_map([space], |row| Ok((row.get::<_, i64>(0)?, stored(row)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, mut record) in records {
        record.made_at = at;
        tx.execute(
            "UPDATE space_changes SET record=?2 WHERE id=?1",
            params![id, Json::<EditRecord>::new(record)],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
