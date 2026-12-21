//! `docs/design/progress.md` says why these blockers are the issue's own.
use anyhow::{Result, bail};
use shoal_forge_types::items::{
    dependency::{BlockerChange, Recorded, Unrecordable},
    reference::ItemRef,
};
use shoal_store::Write;

use crate::follow_ups::FollowUps;

mod forge;
pub(crate) mod lines;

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

pub fn added(answer: Result<Recorded, Unrecordable>) -> BlockerChange {
    match answer {
        Ok(Recorded::Added) => BlockerChange::Dependency,
        Ok(Recorded::Existing) => BlockerChange::Existing,
        Err(reason) => BlockerChange::Line { reason },
    }
}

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

struct Removed {
    line: bool,
    follow_ups: FollowUps,
}

fn record_removed(tx: &Write<'_>, issue: &ItemRef, blocker: &ItemRef, shown: bool) -> Removed {
    let own_line = lines::remove(tx, issue, blocker);
    Removed {
        line: own_line.is_some() | shown,
        follow_ups: own_line.unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests;
