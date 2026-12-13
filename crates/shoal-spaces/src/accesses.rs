//! Which worktrees each space has access to: read or write, with or
//! without a hold. See `docs/design/spaces.md#worktree-access`.
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::space_ids::SpaceId;

pub mod records;

/// What one removal does to a worktree that a space it takes has access
/// to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    /// A space the removal leaves works in the worktree, so it stays; the
    /// access of each space the removal takes ends.
    Stays,
    /// The removal takes the space that works in the worktree, and no
    /// space it leaves holds it, so the worktree goes with the removal
    /// record of `worker`.
    Goes { worker: SpaceId },
    /// The removal takes the space that works in the worktree, which
    /// `holder`, a space it leaves, holds. No removal leaves a worktree
    /// behind yet, so the removal is refused until `holder` releases it.
    Held { holder: SpaceId },
    /// The removal takes the last spaces that hold a worktree whose worker
    /// is gone, which no removal record takes with it yet, so the removal
    /// is refused.
    Stranded,
}

/// The spaces one removal takes, as a parent goes with the spaces below
/// it.
pub struct Taken<'a>(pub &'a [SpaceId]);

impl Taken<'_> {
    fn has(&self, space: &SpaceId) -> bool {
        self.0.contains(space)
    }
}

/// What the removal that takes `taken` does to the worktree `worker` works
/// in and `accessors` have access to; `None` when it takes no space with
/// access to it.
pub fn fate(worker: Option<&SpaceId>, accessors: &[SpaceAccess], taken: &Taken) -> Option<Fate> {
    let touches = (accessors.iter()).any(|access| taken.has(&access.space));
    if !touches && !worker.is_some_and(|worker| taken.has(worker)) {
        return None;
    }
    let holder = (accessors.iter())
        .find(|access| access.hold && !taken.has(&access.space))
        .map(|access| access.space.clone());
    Some(match (worker, holder) {
        (Some(worker), _) if !taken.has(worker) => Fate::Stays,
        (Some(_), Some(holder)) => Fate::Held { holder },
        (Some(worker), None) => Fate::Goes {
            worker: worker.clone(),
        },
        (None, Some(_)) => Fate::Stays,
        (None, None) => Fate::Stranded,
    })
}

#[cfg(test)]
mod tests;
