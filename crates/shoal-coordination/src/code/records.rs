//! The rows of code references.
use shoal_store::Write;
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    code::{CodeAt, CodeRef, CodeState, Lines},
    space_names::SpaceName,
    threads::ThreadSpace,
};
use shoal_refs::CommitId;
use shoal_store::records::Json;

use super::NewCode;

shoal_store::stored_record! {
    /// What a code reference's row keeps beside the columns its
    /// constraints name.
    CodeRecord(StoredCode) in thread_code.record;
    schema = crate::SCHEMA;
    samples = tests::records();
}

/// What a code reference's record holds: the space it was made in, the
/// file and versions it points at, and the snippet of its lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredCode {
    pub(super) space_name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) commit: Option<CommitId>,
    pub(super) path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) blob: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) snippet: Option<String>,
    pub(super) latest_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) latest_blob: Option<String>,
}

const CODE: &str = "SELECT c.id,c.post_id,c.space_id,s.record AS space_record,
        s.number AS space_number,c.start,c.end,c.latest_start,c.latest_end,c.state,c.record
    FROM thread_code c LEFT JOIN spaces s ON s.id=c.space_id";

fn stored(row: &rusqlite::Row<'_>) -> rusqlite::Result<StoredCode> {
    Ok(row.get::<_, Json<CodeRecord>>("record")?.into_inner())
}

/// The lines the columns `start` and `end` hold, none for a whole file.
fn lines(row: &rusqlite::Row<'_>, start: &str, end: &str) -> rusqlite::Result<Option<Lines>> {
    Ok(match (row.get(start)?, row.get(end)?) {
        (Some(start), Some(end)) => Some(Lines { start, end }),
        _ => None,
    })
}

fn code(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, CodeRef)> {
    let stored = stored(row)?;
    let name = shoal_store::space_records::name_if_any(row, "space_record")?;
    let code = CodeRef {
        id: row.get("id")?,
        space: ThreadSpace {
            id: row.get("space_id")?,
            name: Some(name.unwrap_or(stored.space_name)),
            number: row.get("space_number")?,
        },
        commit: stored.commit,
        original: CodeAt {
            path: stored.path,
            lines: lines(row, "start", "end")?,
            blob: stored.blob,
        },
        snippet: stored.snippet,
        latest: CodeAt {
            path: stored.latest_path,
            lines: lines(row, "latest_start", "latest_end")?,
            blob: stored.latest_blob,
        },
        state: row.get("state")?,
    };
    Ok((row.get("post_id")?, code))
}

/// The references of the posts `posts`, by post, each post's in order.
pub(crate) fn of_posts(db: &Connection, posts: &[i64]) -> Result<HashMap<i64, Vec<CodeRef>>> {
    let found = db
        .prepare(&format!(
            "{CODE} WHERE c.post_id IN (SELECT value FROM json_each(?1)) ORDER BY c.id"
        ))?
        .query_map([serde_json::to_string(posts)?], code)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by_post: HashMap<i64, Vec<CodeRef>> = HashMap::new();
    for (post, code) in found {
        by_post.entry(post).or_default().push(code);
    }
    Ok(by_post)
}

/// Record `new` as a reference of the post `post`, followed to where it was
/// made.
pub(crate) fn insert(tx: &Write<'_>, post: i64, new: &NewCode) -> Result<()> {
    let (start, end) = new.at.lines.map(|lines| (lines.start, lines.end)).unzip();
    let record = StoredCode {
        space_name: new.space_name.clone(),
        commit: new.commit.clone(),
        path: new.at.path.clone(),
        blob: new.at.blob.clone(),
        snippet: new.snippet.clone(),
        latest_path: new.at.path.clone(),
        latest_blob: new.at.blob.clone(),
    };
    tx.execute(
        "INSERT INTO thread_code(post_id,space_id,repository_id,start,end,latest_start,
                latest_end,state,record)
            VALUES (?1,?2,?3,?4,?5,?4,?5,?6,?7)",
        params![
            post,
            new.space_id,
            new.repository_id,
            start,
            end,
            CodeState::Unchanged,
            Json::<CodeRecord>::new(record)
        ],
    )?;
    Ok(())
}

/// Move the reference `id` to `latest` in `state`, unless it was followed
/// from `from` meanwhile; whether it moved.
pub(super) fn follow(
    tx: &Write<'_>,
    id: i64,
    from: &CodeAt,
    latest: &CodeAt,
    state: CodeState,
) -> Result<bool> {
    let recorded = tx
        .query_row("SELECT record FROM thread_code WHERE id=?1", [id], |row| {
            stored(row)
        })
        .optional()?;
    let Some(mut record) = recorded else {
        return Ok(false);
    };
    if !followed_from(&record.latest_path, record.latest_blob.as_ref(), from) {
        return Ok(false);
    }
    record.latest_path = latest.path.clone();
    record.latest_blob = latest.blob.clone();
    let (start, end) = latest.lines.map(|lines| (lines.start, lines.end)).unzip();
    tx.execute(
        "UPDATE thread_code SET latest_start=?2,latest_end=?3,state=?4,record=?5 WHERE id=?1",
        params![id, start, end, state, Json::<CodeRecord>::new(record)],
    )?;
    Ok(true)
}

/// Every file version the references and edits in the worktree of the
/// space `space` keep.
pub(super) fn kept(db: &Connection, space: &SpaceId) -> Result<Vec<String>> {
    let references = db
        .prepare("SELECT record FROM thread_code WHERE space_id=?1")?
        .query_map([space], stored)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let edits = crate::edits::records::kept_blobs(db, space)?;
    Ok(versions(references, edits))
}

/// The file versions `references` and the versions `edits` keep, each
/// once, in order.
fn versions(references: Vec<StoredCode>, edits: Vec<String>) -> Vec<String> {
    let kept = (references.into_iter())
        .flat_map(|code| [code.blob, code.latest_blob])
        .flatten()
        .chain(edits);
    kept.collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The spaces whose references or edits keep file versions in the
/// repository `repository`.
pub(super) fn spaces_in(db: &Connection, repository: &RepositoryId) -> Result<Vec<SpaceId>> {
    let mut spaces: std::collections::BTreeSet<SpaceId> = db
        .prepare("SELECT space_id FROM thread_code WHERE repository_id=?1")?
        .query_map([repository], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    spaces.extend(crate::edits::records::spaces_in(db, repository)?);
    Ok(spaces.into_iter().collect())
}

/// Whether code last followed to `path` at `blob` is still where `from`
/// says, so that following it on from there loses no move made meanwhile.
pub(crate) fn followed_from(path: &str, blob: Option<&String>, from: &CodeAt) -> bool {
    path == from.path && blob == from.blob.as_ref()
}

#[cfg(test)]
mod tests;
