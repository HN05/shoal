//! The blockers an issue records itself, apart from any space, which
//! `shoal issue edit` and `shoal issue open` add and remove: dependencies
//! on the forge, and lines of the issue's "Blocked by" section where the
//! forge records none. `docs/design/progress.md` says why they are the
//! issue's own.
use anyhow::{Result, bail};
use shoal_forge_types::items::{
    dependency::{BlockerChange, Recorded, Unrecordable},
    reference::ItemRef,
};
use shoal_store::Write;

use crate::follow_ups::FollowUps;

mod forge;
pub(crate) mod lines;

pub use forge::Changed;

/// Refuse a change of the blockers of `issue` that names the issue itself,
/// or an item that is no issue or PR.
pub fn check<'a>(issue: &ItemRef, blockers: impl IntoIterator<Item = &'a ItemRef>) -> Result<()> {
    for blocker in blockers {
        if blocker.kind().item().is_none() {
            bail!("{blocker} is no issue or PR, so it blocks no issue");
        }
        if blocker.identity() == issue.identity() {
            bail!("#{} cannot block itself", issue.number().get());
        }
    }
    Ok(())
}

/// What adding a blocker did, as the forge answered: a dependency, one it
/// recorded already, or else a line of the issue's section.
pub fn added(answer: Result<Recorded, Unrecordable>) -> BlockerChange {
    match answer {
        Ok(Recorded::Added) => BlockerChange::Dependency,
        Ok(Recorded::Existing) => BlockerChange::Existing,
        Err(reason) => BlockerChange::Line { reason },
    }
}

/// Runs in the caller's transaction once `change` added `blocker` to
/// `issue`: lists a line where the change asks for one.
fn record_added(
    tx: &Write<'_>,
    issue: &ItemRef,
    blocker: &ItemRef,
    change: &BlockerChange,
) -> FollowUps {
    match change {
        BlockerChange::Line { .. } => lines::add(tx, issue, blocker),
        BlockerChange::Dependency | BlockerChange::Existing | BlockerChange::Removed { .. } => {
            FollowUps::default()
        }
    }
}

/// What removing a blocker took off besides its dependency.
struct Removed {
    /// Whether the issue's line of it went.
    line: bool,
    follow_ups: FollowUps,
}

/// Runs in the caller's transaction once the forge no longer records
/// `blocker` blocking `issue`: drops the issue's line of it. `shown` says
/// whether the caller took a line of it, whoever wrote it, out of the
/// body.
fn record_removed(tx: &Write<'_>, issue: &ItemRef, blocker: &ItemRef, shown: bool) -> Removed {
    let own_line = lines::remove(tx, issue, blocker);
    Removed {
        line: own_line.is_some() | shown,
        follow_ups: own_line.unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests;
