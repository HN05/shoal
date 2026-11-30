//! The preconditions on a thread that a writer reads again in its own
//! transaction, since a post, a forward or a resolution may commit after
//! the caller's earlier read.
use anyhow::{Context as _, Result};
use rusqlite::params;
use shoal_protocol::threads::Side;
use shoal_store::Write;

/// Where a surface that an answer was checked against stands in its thread.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Offer {
    /// It is still the latest surface its side posted, the only one that
    /// takes actions.
    Latest,
    /// Its side posted the surface `latest` since.
    Replaced { latest: i64 },
}

/// Where the surface of the post `answered`, which the side across from
/// `side` offered in the thread `id`, stands now.
pub(super) fn offer(tx: &Write<'_>, id: i64, side: Side, answered: i64) -> Result<Offer> {
    // Only Shoal's notices, which offer no surface, are ever deleted, so
    // the answered post stays among these.
    let latest: i64 = tx
        .query_row(
            "SELECT MAX(id) FROM thread_posts WHERE thread_id=?1 AND side=?2 AND ui IS NOT NULL",
            params![id, side.other()],
            |row| row.get::<_, Option<i64>>(0),
        )?
        .context("the thread has no surface to answer")?;
    Ok(match latest == answered {
        true => Offer::Latest,
        false => Offer::Replaced { latest },
    })
}
