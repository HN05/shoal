use super::Workspace;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_refs::{BranchName, CommitId};

shoal_states::states!(
    CheckpointCause {
        Manual => "manual",
        AgentStopped => "agent_stopped",
        Restore => "restore",
        Removal => "removal",
        Start => "start",
        Refresh => "refresh",
    }
);

impl CheckpointCause {
    /// Whether the archive limit caps the unsaved files the checkpoint
    /// keeps: only for an agent's exit or stop, which nobody asked for and
    /// whose files stay in the worktree. Any other checkpoint is asked for
    /// or may hold their last copy.
    pub fn capped(self) -> bool {
        self == Self::AgentStopped
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Checkpoint {
    pub worktree_id: WorktreeId,
    pub repository_id: RepositoryId,
    pub number: CheckpointNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub cause: CheckpointCause,
    pub branch: Option<BranchName>,
    pub head: CommitId,
    /// HEAD, or a commit on top of it with the unsaved files.
    pub commit: CommitId,
    /// Unsaved files were not kept: they exceeded the archive limit of a
    /// capped checkpoint, or included a nested repository or a changed
    /// submodule.
    pub files_omitted: bool,
    pub created_at: crate::time::UnixTime,
    pub expires_at: crate::time::UnixTime,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestoredCheckpoint {
    pub workspace: Workspace,
    pub checkpoint: Checkpoint,
    pub replaced: Checkpoint,
}
