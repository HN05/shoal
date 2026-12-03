//! What the hub records of each member's link and of its leaving, so that
//! a decision reads in its own write whether a machine is back.
//! `docs/design/hub.md` (Taking over a space) says why.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::member_ids::MemberId;
use shoal_store::Write;

use super::record::{self, OpenLink};

/// Record that the hub registered `link` of the member `id`, which is back
/// and no longer leaving. A link the same daemon run registered later stays
/// recorded, since two admissions may record their links in either order.
pub(crate) fn opened(tx: &Write<'_>, id: &MemberId, link: OpenLink) -> Result<()> {
    record::update(tx, id, |stored| {
        if !superseded(stored.link.as_ref(), &link) {
            stored.link = Some(link);
        }
        stored.leaving = false;
    })?;
    Ok(())
}

/// Whether `recorded`, the link recorded open, is one the daemon run of
/// `link` registered after it.
fn superseded(recorded: Option<&OpenLink>, link: &OpenLink) -> bool {
    recorded.is_some_and(|recorded| recorded.run == link.run && recorded.token > link.token)
}

/// Record that `link` of the member `id` ended, unless a newer one replaced
/// it.
pub(crate) fn closed(tx: &Write<'_>, id: &MemberId, link: &OpenLink) -> Result<()> {
    record::update(tx, id, |stored| {
        if stored.link.as_ref() == Some(link) {
            stored.link = None;
        }
    })?;
    Ok(())
}

/// Whether a link of the member `id` that the daemon run `run` registered
/// is open.
pub(crate) fn is_open(tx: &Connection, id: &MemberId, run: &str) -> Result<bool> {
    let stored = record::stored(tx, id)?;
    Ok(stored
        .and_then(|stored| stored.link)
        .is_some_and(|link| link.run == run))
}

/// Record whether the member `id` is leaving: it hands its spaces over, or
/// it stays after all.
pub(crate) fn set_leaving(tx: &Write<'_>, id: &MemberId, leaving: bool) -> Result<()> {
    record::update(tx, id, |stored| stored.leaving = leaving)?;
    Ok(())
}

/// Whether the member `id` is leaving.
pub(crate) fn is_leaving(tx: &Connection, id: &MemberId) -> Result<bool> {
    Ok(record::stored(tx, id)?.is_some_and(|stored| stored.leaving))
}

#[cfg(test)]
mod tests;
