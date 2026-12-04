use super::{Forwarding, Target};
use crate::recovery::ReconcileOptions;
use crate::space_names::SpaceSelector;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::execution_ids::ExecutionId;

/// A piece of the JSON of a workspace's saved work, which the client joins:
/// a saved command's arguments alone may outgrow a frame.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SavedPiece(pub String);

/// Requests that keep, restore and repair workspace state: checkpoints,
/// saved work and reconciliation.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryMethod {
    /// Keep the workspace's HEAD and unsaved files in a new checkpoint.
    Checkpoint {
        workspace: SpaceSelector,
        name: Option<String>,
    },
    /// A page of an existing workspace's checkpoints numbered after `after`;
    /// none when no workspace matches.
    Checkpoints {
        workspace: SpaceSelector,
        after: Option<CheckpointNumber>,
    },
    /// Return a workspace to one of its checkpoints.
    RestoreCheckpoint {
        workspace: SpaceSelector,
        checkpoint: CheckpointNumber,
    },
    /// What an existing space saved for `shoal resume`.
    Saved { space: SpaceSelector },
    /// The caller restored the saved agents and stopped commands of
    /// `executions` in an existing space without a tracked wrapper, as an
    /// agent that runs its own way does: the daemon forgets them.
    Restored {
        space: SpaceSelector,
        executions: Vec<ExecutionId>,
    },
    /// Claim, for a restore the caller runs, the saved agent or last
    /// session of `execution` in an existing space, with the stopped
    /// commands no other restore holds. The daemon answers with them as the
    /// restore reads them, in [`SavedPiece`]s of their JSON. The claim lasts
    /// until the restored agent starts, the caller releases it, the
    /// `claimant` process that runs the restore ends, or the daemon starts.
    ClaimSaved {
        space: SpaceSelector,
        execution: ExecutionId,
        claimant: crate::processes::Identity,
    },
    /// Release what a restore that did not start claimed of `executions`.
    ReleaseSaved {
        space: SpaceSelector,
        executions: Vec<ExecutionId>,
    },
    /// Take the stopped commands of an existing space that no restore
    /// holds, which the caller reports to its user once: the daemon answers
    /// with them, in [`SavedPiece`]s of their JSON, and forgets them.
    TakeCommands { space: SpaceSelector },
    /// What each visible space that saved anything saved, in brief.
    SavedSummaries,
    /// Inspect one workspace, or all, and with `options` repair what verifies.
    Reconcile {
        workspace: Option<SpaceSelector>,
        options: ReconcileOptions,
    },
}

impl RecoveryMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::Checkpoints { .. } | Self::Saved { .. } | Self::SavedSummaries => true,
            Self::Checkpoint { .. }
            | Self::RestoreCheckpoint { .. }
            | Self::Restored { .. }
            | Self::ClaimSaved { .. }
            | Self::ReleaseSaved { .. }
            | Self::TakeCommands { .. }
            | Self::Reconcile { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::Checkpoints { .. }
            | Self::Saved { .. }
            | Self::Restored { .. }
            | Self::ReleaseSaved { .. }
            | Self::SavedSummaries => true,
            Self::Checkpoint { .. }
            | Self::RestoreCheckpoint { .. }
            | Self::ClaimSaved { .. }
            | Self::TakeCommands { .. }
            | Self::Reconcile { .. } => false,
        }
    }
}

impl RecoveryMethod {
    /// Each reads or changes what the workspace keeps; a summary of every
    /// space is a listing of the caller's machine.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::Checkpoint { .. }
            | Self::Checkpoints { .. }
            | Self::RestoreCheckpoint { .. }
            | Self::Saved { .. }
            | Self::Restored { .. }
            | Self::ClaimSaved { .. }
            | Self::ReleaseSaved { .. }
            | Self::TakeCommands { .. }
            | Self::Reconcile { .. } => Forwarding::Online,
            Self::SavedSummaries => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Checkpoint { workspace, .. }
            | Self::Checkpoints { workspace, .. }
            | Self::RestoreCheckpoint { workspace, .. }
            | Self::Saved { space: workspace }
            | Self::Restored {
                space: workspace, ..
            }
            | Self::ClaimSaved {
                space: workspace, ..
            }
            | Self::ReleaseSaved {
                space: workspace, ..
            }
            | Self::TakeCommands { space: workspace } => Some(Target::Space(workspace)),
            Self::Reconcile { workspace, .. } => workspace.as_ref().map(Target::Space),
            Self::SavedSummaries => None,
        }
    }
}
