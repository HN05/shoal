//! `specs/worktree_removals.qnt` models what a removal does to the worktrees
//! its spaces reach.
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::space_ids::SpaceId;

use crate::replicas::WorktreeCopy;

mod changes;
pub(crate) mod operations;
pub mod records;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    Stays,
    Goes { with: SpaceId },
}

pub struct Taken<'a>(pub &'a [SpaceId]);

impl Taken<'_> {
    fn has(&self, space: &SpaceId) -> bool {
        self.0.contains(space)
    }
}

pub fn fate(
    (copy, worker): (WorktreeCopy, Option<&SpaceId>),
    accessors: &[SpaceAccess],
    taken: &Taken,
) -> Option<Fate> {
    let touched = (accessors.iter()).any(|access| taken.has(&access.space));
    if !touched && !worker.is_some_and(|worker| taken.has(worker)) {
        return None;
    }
    let kept_outside = worker.is_some_and(|worker| !taken.has(worker))
        || (accessors.iter()).any(|access| copy.kept_by(access) && !taken.has(&access.space));
    if kept_outside {
        return Some(Fate::Stays);
    }
    let first = |held: bool| {
        (taken.0.iter()).find(|space| {
            (accessors.iter())
                .any(|access| access.space == **space && (copy.kept_by(access) || !held))
        })
    };
    let with = (worker.filter(|worker| taken.has(worker)))
        .or_else(|| first(true))
        .or_else(|| first(false))?;
    Some(Fate::Goes { with: with.clone() })
}

#[cfg(test)]
mod tests;
