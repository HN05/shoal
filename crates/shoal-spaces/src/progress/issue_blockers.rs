//! The blockers an issue records itself, apart from any space, which
//! `shoal issue edit` and `shoal issue open` add and remove: dependencies
//! on the forge, and lines of the issue's "Blocked by" section where the
//! forge records none. `docs/design/progress.md` says how they meet the
//! blockers of spaces.
use anyhow::{Result, bail};
use shoal_forge_types::items::{
    dependency::{BlockerChange, Recorded, Unrecordable},
    reference::ItemRef,
};
use shoal_store::Write;
use std::collections::BTreeSet;

use super::{
    Plan, blocker_sections, clearing::Cleared, clearing::record_cleared, dependencies, rows, write,
};
use crate::follow_ups::FollowUps;
use crate::time::UnixTime;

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
/// `issue`: lists a line where the change asks for one, and hands the
/// dependency over to the issue, so no space's blocker removes it when it
/// goes, nor a removal or write Shoal queued.
fn record_added(
    tx: &Write<'_>,
    issue: &ItemRef,
    blocker: &ItemRef,
    change: &BlockerChange,
    now: UnixTime,
) -> Result<FollowUps> {
    if matches!(change, BlockerChange::Line { .. }) {
        lines::add(tx, issue, blocker);
    }
    let pair = dependencies::Pair::of(issue, blocker);
    let mut follow_ups = FollowUps::default();
    for (id, (before, _)) in rows::every(&tx.state()) {
        let after = before.clone().taken_over(&pair);
        let (_, written) = write(tx, &id, &before, after, &[], now)?;
        follow_ups = follow_ups.and(written);
    }
    let pairs = BTreeSet::from([pair]);
    dependencies::forget_removals(tx, &pairs);
    dependencies::writes::forget(tx, &pairs);
    Ok(follow_ups)
}

/// What removing a blocker took off besides its dependency.
struct Removed {
    /// Whether the issue's line of it went.
    line: bool,
    /// The spaces whose blockers it lifted.
    cleared: Vec<Cleared>,
    follow_ups: FollowUps,
}

/// Runs in the caller's transaction once the forge no longer records
/// `blocker` blocking `issue`: drops the issue's line of it, which the body
/// `shown` whoever wrote it, and lifts every space's blocker that the
/// dependency or a line records.
fn record_removed(
    tx: &Write<'_>,
    issue: &ItemRef,
    blocker: &ItemRef,
    shown: bool,
    now: UnixTime,
) -> Result<Removed> {
    if shown {
        // A rewrite of the section leaves out what no blocker lists.
        blocker_sections::queue(tx, &[issue.url().to_owned()]);
    }
    let mut removed = Removed {
        line: lines::remove(tx, issue, blocker) | shown,
        cleared: Vec::new(),
        follow_ups: FollowUps::default(),
    };
    for (id, (before, _)) in rows::every(&tx.state()) {
        removed.line |= lists_line(&before, issue, blocker);
        let (after, lifted) = before.clone().lifted_from(issue, blocker);
        let (cleared, follow_ups) = record_cleared(tx, &id, &before, after, lifted, now)?;
        removed.cleared.extend(cleared);
        removed.follow_ups = removed.follow_ups.and(follow_ups);
    }
    // The forge removed it already.
    let pair = BTreeSet::from([dependencies::Pair::of(issue, blocker)]);
    dependencies::forget_removals(tx, &pair);
    Ok(removed)
}

/// Whether a line of the section of `issue` lists a blocker of `plan` that
/// names `blocker`.
fn lists_line(plan: &Plan, issue: &ItemRef, blocker: &ItemRef) -> bool {
    (plan.blockers.iter())
        .any(|stored| stored.records(issue, blocker) && stored.section().is_some())
}

#[cfg(test)]
mod tests;
