//! The preconditions on a thread that a writer reads again in its own
//! transaction, since a post, a forward or a resolution may commit after
//! the caller's earlier read.
use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::{Holder, Sender, Side, Thread};
use shoal_store::Write;

use super::records;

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
    let state = tx.state();
    let offers = (super::stored::posts(&state, id).into_iter())
        .filter(|post| post.side == Some(side.other()) && post.ui.is_some());
    let latest =
        (offers.map(|post| post.id).max()).context("the thread has no surface to answer")?;
    Ok(match latest == answered {
        true => Offer::Latest,
        false => Offer::Replaced { latest },
    })
}

/// Refuse the thread `id` for edits of `spaces` once it was resolved or
/// one of them no longer takes part in it.
pub(crate) fn ensure_receiving<'a>(
    tx: &Write<'_>,
    id: i64,
    spaces: impl IntoIterator<Item = &'a SpaceId>,
) -> Result<()> {
    ensure_receives(&records::reread(tx, id)?, spaces)
}

/// Refuse `thread` for edits of `spaces` unless it is open and each of
/// them takes part in it.
pub(crate) fn ensure_receives<'a>(
    thread: &Thread,
    spaces: impl IntoIterator<Item = &'a SpaceId>,
) -> Result<()> {
    ensure!(
        thread.is_open(),
        "thread {} is resolved",
        thread.number.thread()
    );
    for space in spaces {
        ensure!(
            thread.has_party(space),
            "thread {} is not one the space of the edits takes part in",
            thread.number.thread()
        );
    }
    Ok(())
}

/// Who took each side of a thread when a caller checked the side it acts
/// from.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    holder: Holder,
    opener: (Sender, Option<SpaceId>),
}

impl Seen {
    pub(super) fn of(thread: &Thread) -> Self {
        Self {
            holder: thread.holder.clone(),
            opener: opener(thread),
        }
    }
}

/// Refuse `thread` once its `side` went to another party than `seen`
/// names.
pub(super) fn ensure_side_kept(thread: &Thread, side: Side, seen: &Seen) -> Result<()> {
    match side {
        Side::Holder => records::ensure_held_by(thread, &seen.holder),
        Side::Opener => {
            ensure!(
                opener(thread) == seen.opener,
                "{} opens thread {} now; act on it again if it is still yours",
                thread.party(Side::Opener),
                thread.number.thread()
            );
            Ok(())
        }
    }
}

/// Who opens `thread`.
fn opener(thread: &Thread) -> (Sender, Option<SpaceId>) {
    (thread.opener, thread.opener_id().cloned())
}
