//! The preconditions on a thread that a writer reads again in its own
//! transaction, since a post, a forward or a resolution may commit after
//! the caller's earlier read.
use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::threads::{Holder, Sender, Side, Thread};
use shoal_store::Write;

use super::records;

#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Offer {
    Latest,
    Replaced { latest: i64 },
}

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

pub(crate) fn ensure_receiving<'a>(
    tx: &Write<'_>,
    id: i64,
    spaces: impl IntoIterator<Item = &'a SpaceId>,
) -> Result<()> {
    ensure_receives(&records::reread(tx, id)?, spaces)
}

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

fn opener(thread: &Thread) -> (Sender, Option<SpaceId>) {
    (thread.opener, thread.opener_id().cloned())
}
