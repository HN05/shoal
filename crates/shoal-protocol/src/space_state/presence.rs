//! The presence region: whether a space exists here and what its worktree
//! does.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::SpaceSnapshot;
use crate::state::WorkspaceState;
use crate::transfer::MovePhase;

/// Whether the space exists here and what its worktree does. A chat is
/// ready unless a move carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Presence {
    /// Setup prepares the worktree, or waits for what it needs first.
    Preparing,
    Ready,
    Stopping,
    Updating,
    Reconciling,
    /// The worktree returns to a checkpoint.
    Restoring,
    Removing,
    Failed,
    /// A move to another machine carries the space, whatever its worktree
    /// does.
    Moving {
        phase: MovePhase,
    },
}

impl Presence {
    pub(super) fn of(snapshot: &SpaceSnapshot) -> Self {
        if let Some(phase) = snapshot.moving {
            return Self::Moving { phase };
        }
        match snapshot.worktree {
            None | Some(WorkspaceState::Ready) => Self::Ready,
            Some(WorkspaceState::Preparing) => Self::Preparing,
            Some(WorkspaceState::Stopping) => Self::Stopping,
            Some(WorkspaceState::Updating) => Self::Updating,
            Some(WorkspaceState::Reconciling) => Self::Reconciling,
            Some(WorkspaceState::Restoring) => Self::Restoring,
            Some(WorkspaceState::Removing) => Self::Removing,
            Some(WorkspaceState::Failed) => Self::Failed,
        }
    }

    /// Whether a move delivered the space to another machine, so it ends
    /// here.
    pub fn moved_away(self) -> bool {
        self == Self::Moving {
            phase: MovePhase::Delivered,
        }
    }
}

#[cfg(test)]
mod tests;
