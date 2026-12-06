//! The edits posts point at, by the entry that holds each and its number.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::edits::EditDiff;
use shoal_store::{Write, log::Sequence};

use super::{Names, index, loading};

/// Record that the post `post` points at the edits `named` names.
pub fn point(tx: &Write<'_>, post: i64, named: &[(SpaceId, u32)]) -> Result<()> {
    for edit in super::named(tx, named)? {
        tx.prepare_cached(
            "INSERT OR IGNORE INTO thread_post_edits(post_id,sequence,number) VALUES (?1,?2,?3)",
        )?
        .execute(params![post, edit.sequence, edit.number])?;
    }
    Ok(())
}

/// The edits each of the posts `posts` points at, by post, with their
/// lines up to a snippet's length.
pub fn of_posts(db: &Connection, posts: &[i64]) -> Result<HashMap<i64, Vec<EditDiff>>> {
    let pointed = pointed(db, posts)?;
    let mut sequences: Vec<Sequence> = pointed.iter().map(|(_, sequence, _)| *sequence).collect();
    sequences.sort_unstable();
    sequences.dedup();
    let edits = loading::load(db, index::at(db, &sequences)?)?;
    let mut names = Names::new(db);
    let mut by_post: HashMap<i64, Vec<EditDiff>> = HashMap::new();
    for (post, sequence, number) in pointed {
        let found = (edits.iter()).find(|edit| edit.sequence == sequence && edit.number == number);
        if let Some(edit) = found {
            let diff = edit.diff(&mut names)?.cut_to_snippet();
            by_post.entry(post).or_default().push(diff);
        }
    }
    Ok(by_post)
}

/// What each of the posts `posts` points at, as its post, entry and
/// number, in the order the edits were recorded.
fn pointed(db: &Connection, posts: &[i64]) -> Result<Vec<(i64, Sequence, u32)>> {
    let mut statement = db.prepare_cached(
        "SELECT post_id,sequence,number FROM thread_post_edits
            WHERE post_id IN (SELECT value FROM json_each(?1)) ORDER BY sequence,number",
    )?;
    let found = statement.query_map([serde_json::to_string(posts)?], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}
