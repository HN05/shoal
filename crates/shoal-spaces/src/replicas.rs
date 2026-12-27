//! A replica is this machine's copy of a worktree whose home is another
//! machine. `docs/design/spaces.md` (Replicas) states the model.
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::model::Access;

mod access;
mod home;
pub(crate) mod homeless;
pub mod locating;
pub(crate) mod making;
pub mod records;
mod setting_up;

pub(crate) use home::joined_machine;
pub(crate) use locating::{Elsewhere, Whereabouts};
pub(crate) use making::Answered;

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

    /// A replica is its machine's own copy, which any space with access to
    /// it sets up.
    pub fn prepared_with(self, access: Access) -> bool {
        access == Access::Write || self == Self::Replica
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

/// The replicas the home lists for the asking machine that `held`, what
/// that machine has now, leaves out: it removed them since it last asked.
pub fn forgotten(listed: &[WorktreeId], held: &[WorktreeId]) -> Vec<WorktreeId> {
    (listed.iter())
        .filter(|worktree| !held.contains(worktree))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
