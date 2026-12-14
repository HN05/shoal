//! Which worktrees each space has access to: read or write, with or
//! without a hold. See `docs/design/spaces.md#worktree-access`.
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::space_ids::SpaceId;

pub mod records;

/// What one removal does to a worktree that a space it takes has access
/// to, which `specs/worktree_removals.qnt` models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    /// A space the removal leaves works in the worktree or holds it, so it
    /// stays; the access of each space the removal takes ends.
    Stays,
    /// Nothing the removal leaves keeps the worktree, so it goes with the
    /// removal record of `with`: the worker when the removal takes it, else
    /// the first holder it takes, nearest the root first.
    Goes { with: SpaceId },
}

/// The spaces one removal takes, nearest the root first, as a parent goes
/// with the spaces below it.
pub struct Taken<'a>(pub &'a [SpaceId]);

impl Taken<'_> {
    fn has(&self, space: &SpaceId) -> bool {
        self.0.contains(space)
    }
}

/// What the removal that takes `taken` does to the worktree `worker` works
/// in and `accessors` have access to; `None` when it takes no space with
/// access to it. A worktree that only readers reach goes with the first
/// reader the removal takes, as none keeps it.
pub fn fate(worker: Option<&SpaceId>, accessors: &[SpaceAccess], taken: &Taken) -> Option<Fate> {
    let touched = (accessors.iter()).any(|access| taken.has(&access.space));
    if !touched && !worker.is_some_and(|worker| taken.has(worker)) {
        return None;
    }
    let kept_outside = worker.is_some_and(|worker| !taken.has(worker))
        || (accessors.iter()).any(|access| access.hold && !taken.has(&access.space));
    if kept_outside {
        return Some(Fate::Stays);
    }
    let first = |held: bool| {
        (taken.0.iter()).find(|space| {
            (accessors.iter()).any(|access| access.space == **space && (access.hold || !held))
        })
    };
    let with = (worker.filter(|worker| taken.has(worker)))
        .or_else(|| first(true))
        .or_else(|| first(false))?;
    Some(Fate::Goes { with: with.clone() })
}

#[cfg(test)]
mod tests;
