//! A replica is this machine's copy of a worktree whose home is another
//! machine. `docs/design/spaces.md` (Replicas) states the model.
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::worktree_ids::WorktreeId;

pub mod records;

/// The copy of a worktree this machine has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeCopy {
    /// The worktree's home, which keeps its records.
    Home,
    Replica,
}

impl WorktreeCopy {
    /// A home stays while a space holds it, and a replica while any space
    /// has access to it.
    pub fn kept_by(self, access: &SpaceAccess) -> bool {
        match self {
            Self::Home => access.hold,
            Self::Replica => true,
        }
    }
}

/// What a worktree's home sends a machine that asks for a replica of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// That machine has a replica of the worktree, which its new access
    /// reaches.
    Held,
    /// A snapshot of the worktree, which that machine makes a replica from.
    Snapshot,
}

/// `held` is the worktrees of this machine that the asking machine has
/// replicas of.
pub fn sent(worktree: &WorktreeId, held: &[WorktreeId]) -> Sent {
    match held.contains(worktree) {
        true => Sent::Held,
        false => Sent::Snapshot,
    }
}

#[cfg(test)]
mod tests;
