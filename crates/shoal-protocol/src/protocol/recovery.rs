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

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryMethod {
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
    RestoreCheckpoint {
        workspace: SpaceSelector,
        checkpoint: CheckpointNumber,
    },
    Saved {
        space: SpaceSelector,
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
    ReleaseSaved {
        space: SpaceSelector,
        executions: Vec<ExecutionId>,
    },
    /// Take those of the stopped commands of `executions` in an existing
    /// space that no restore holds, which the caller reports to its user
    /// once: the daemon answers with them, in [`SavedPiece`]s of their JSON,
    /// and forgets them.
    TakeCommands {
        space: SpaceSelector,
        executions: Vec<ExecutionId>,
    },
    SavedSummaries,
    Reconcile {
        workspace: Option<SpaceSelector>,
        options: ReconcileOptions,
    },
    /// Keep, as a checkpoint of `workspace` named for the machine `from`,
    /// the work its copy there held beyond the package this machine took
    /// it over from, which that machine retires. Once the daemon answers
    /// with [`Body::Ok`](super::Body::Ok), the caller writes the bundle
    /// `sent` names, or nothing, and ends its side. The daemon answers
    /// again with the checkpoint it kept.
    ReceiveCheckpoint {
        workspace: SpaceSelector,
        from: String,
        sent: crate::model::SentCheckpoint,
    },
}

impl RecoveryMethod {
    pub fn lifetime(&self) -> super::Lifetime {
        match self {
            Self::ReceiveCheckpoint { .. } => super::Lifetime::Open,
            Self::Checkpoint { .. }
            | Self::Checkpoints { .. }
            | Self::RestoreCheckpoint { .. }
            | Self::Saved { .. }
            | Self::ClaimSaved { .. }
            | Self::ReleaseSaved { .. }
            | Self::TakeCommands { .. }
            | Self::SavedSummaries
            | Self::Reconcile { .. } => super::Lifetime::Reply,
        }
    }
}

impl RecoveryMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::Checkpoints { .. } | Self::Saved { .. } | Self::SavedSummaries => true,
            Self::Checkpoint { .. }
            | Self::RestoreCheckpoint { .. }
            | Self::ClaimSaved { .. }
            | Self::ReleaseSaved { .. }
            | Self::TakeCommands { .. }
            | Self::Reconcile { .. }
            | Self::ReceiveCheckpoint { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::Checkpoints { .. }
            | Self::Saved { .. }
            | Self::ReleaseSaved { .. }
            | Self::SavedSummaries => true,
            Self::Checkpoint { .. }
            | Self::RestoreCheckpoint { .. }
            | Self::ClaimSaved { .. }
            | Self::TakeCommands { .. }
            | Self::Reconcile { .. }
            | Self::ReceiveCheckpoint { .. } => false,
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
            | Self::ClaimSaved { .. }
            | Self::ReleaseSaved { .. }
            | Self::TakeCommands { .. }
            | Self::Reconcile { .. } => Forwarding::Online,
            // Raw bytes follow its answer, which only a duplex stream carries.
            Self::ReceiveCheckpoint { .. } => Forwarding::Duplex,
            Self::SavedSummaries => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::Checkpoint { workspace, .. }
            | Self::Checkpoints { workspace, .. }
            | Self::RestoreCheckpoint { workspace, .. }
            | Self::Saved { space: workspace }
            | Self::ClaimSaved {
                space: workspace, ..
            }
            | Self::ReleaseSaved {
                space: workspace, ..
            }
            | Self::TakeCommands {
                space: workspace, ..
            } => Some(Target::Space(workspace)),
            Self::Reconcile { workspace, .. } => workspace.as_ref().map(Target::Space),
            // The machine that retires its copy sends it to the space's.
            Self::SavedSummaries | Self::ReceiveCheckpoint { .. } => None,
        }
    }
}
