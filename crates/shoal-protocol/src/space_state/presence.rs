use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::SpaceSnapshot;
use crate::state::WorkspaceState;
use crate::transfer::MovePhase;

/// A space without a worktree is ready unless a move carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Presence {
    Preparing,
    Ready,
    Stopping,
    Updating,
    Reconciling,
    Restoring,
    Removing,
    Failed,
    Moving { phase: MovePhase },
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

    pub fn workspace(self) -> Option<WorkspaceState> {
        match self {
            Self::Ready => Some(WorkspaceState::Ready),
            Self::Preparing => Some(WorkspaceState::Preparing),
            Self::Stopping => Some(WorkspaceState::Stopping),
            Self::Updating => Some(WorkspaceState::Updating),
            Self::Reconciling => Some(WorkspaceState::Reconciling),
            Self::Restoring => Some(WorkspaceState::Restoring),
            Self::Removing => Some(WorkspaceState::Removing),
            Self::Failed => Some(WorkspaceState::Failed),
            Self::Moving { .. } => None,
        }
    }

    pub fn moved_away(self) -> bool {
        self == Self::Moving {
            phase: MovePhase::Delivered,
        }
    }
}

#[cfg(test)]
mod tests;
