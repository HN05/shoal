//! The posts in findings' threads the reviewer ran for, which it runs for
//! once, whatever came of it, kept in the store so a restart does not run
//! it again.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::daemon::{AwaitedPost, Records};

shoal_store::stored_record! {
    /// The thread of a post the reviewer ran for, beside the post.
    AnsweredRecord(Answered) in review_answered_posts.record;
    schema = crate::SCHEMA;
    samples = tests::answered_posts();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Answered {
    thread_id: i64,
}

/// Of the posts `awaited`, those the reviewer has not run for, as
/// `answered` lists those it ran for.
pub(crate) fn unanswered(
    awaited: &[AwaitedPost],
    answered: &HashSet<AwaitedPost>,
) -> Vec<AwaitedPost> {
    (awaited.iter())
        .filter(|post| !answered.contains(post))
        .copied()
        .collect()
}

/// Of the posts `answered` lists, those that no longer wait, as `awaited`
/// lists those that do.
pub(crate) fn no_longer_awaited(
    answered: &HashSet<AwaitedPost>,
    awaited: &[AwaitedPost],
) -> Vec<AwaitedPost> {
    (answered.iter())
        .filter(|post| !awaited.contains(post))
        .copied()
        .collect()
}

/// The posts in findings' threads that wait for an answer the reviewer has
/// not run for, forgetting that it ran for those that no longer wait.
pub(crate) fn pending(tx: &Write<'_>, records: &dyn Records) -> Result<Vec<AwaitedPost>> {
    let awaited = records.threads().awaiting_answers(tx)?;
    let ran_for = answered(tx)?;
    forget(tx, &no_longer_awaited(&ran_for, &awaited))?;
    Ok(unanswered(&awaited, &ran_for))
}

/// The posts the reviewer ran for.
pub(crate) fn answered(db: &Connection) -> Result<HashSet<AwaitedPost>> {
    let mut statement = db.prepare("SELECT post_id, record FROM review_answered_posts")?;
    let rows = statement.query_map([], |row| {
        Ok(AwaitedPost {
            thread: row
                .get::<_, Json<AnsweredRecord>>(1)?
                .into_inner()
                .thread_id,
            post: row.get(0)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record that the reviewer runs for the post `awaited`.
pub(crate) fn record(tx: &Write<'_>, awaited: AwaitedPost) -> Result<()> {
    tx.execute(
        "INSERT INTO review_answered_posts(post_id, record) VALUES (?1,?2)
         ON CONFLICT(post_id) DO NOTHING",
        params![
            awaited.post,
            Json::<AnsweredRecord>::new(Answered {
                thread_id: awaited.thread
            })
        ],
    )?;
    Ok(())
}

/// Forget the posts `posts`, which no longer wait.
pub(crate) fn forget(tx: &Write<'_>, posts: &[AwaitedPost]) -> Result<()> {
    let mut delete = tx.prepare("DELETE FROM review_answered_posts WHERE post_id=?1")?;
    for post in posts {
        delete.execute([post.post])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
