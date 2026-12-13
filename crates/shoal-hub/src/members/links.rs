//! These records let a decision read in its own write whether a machine is
//! back.
use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_store::{State, Write};

use super::record::{self, OpenLink};

/// A link the same daemon run registered later stays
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

fn superseded(recorded: Option<&OpenLink>, link: &OpenLink) -> bool {
    recorded.is_some_and(|recorded| recorded.run == link.run && recorded.token > link.token)
}

pub(crate) fn closed(tx: &Write<'_>, id: &MemberId, link: &OpenLink) -> Result<()> {
    record::update(tx, id, |stored| {
        if stored.link.as_ref() == Some(link) {
            stored.link = None;
        }
    })?;
    Ok(())
}

pub(crate) fn is_open(state: &State, id: &MemberId, run: &str) -> bool {
    let stored = record::stored(state, id);
    (stored.and_then(|stored| stored.link.as_ref())).is_some_and(|link| link.run == run)
}

pub(crate) fn set_leaving(tx: &Write<'_>, id: &MemberId, leaving: bool) -> Result<()> {
    record::update(tx, id, |stored| stored.leaving = leaving)?;
    Ok(())
}

pub(crate) fn is_leaving(state: &State, id: &MemberId) -> bool {
    record::stored(state, id).is_some_and(|stored| stored.leaving)
}

#[cfg(test)]
mod tests;
