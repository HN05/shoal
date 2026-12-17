use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;

use super::{
    resume::{Queued, Resumable, StoppedCommands},
    starts::Started,
    transfer::Imports,
};
use crate::output::batch::Failure;
use shoal_protocol::model::{
    Checkpoint, QueueEntry, RemovedSpace, RestoredCheckpoint, RestoredWorktree, Space,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Reopened {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    pub space: Space,
    pub removed: RemovedSpace,
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents_saved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<Queued>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct DiscardedAgents {
    pub discarded: Vec<ExecutionId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launches: Vec<QueueEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<super::agents::Skipped>,
    pub failed: Vec<Failure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Restorable {
    pub removed: Vec<RemovedSpace>,
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Restored {
        Reopened(Reopened),
        Imports(Imports),
        Discarded(DiscardedAgents),
        Checkpoint(RestoredCheckpoint),
        Checkpoints(Vec<Checkpoint>),
        Restorable(Restorable),
        Queued(Queued),
        Commands(StoppedCommands),
        Resumable(Resumable),
        Started(Started),
        Worktrees(Vec<RestoredWorktree>),
    }
}
