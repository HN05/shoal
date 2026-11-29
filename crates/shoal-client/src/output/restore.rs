//! What `shoal restore` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;

use super::{
    resume::{Queued, Resumable, StoppedCommands},
    starts::Started,
    transfer::Imports,
};
use crate::output::{batch::Failure, outputs};
use shoal_protocol::model::{Checkpoint, QueueEntry, RemovedSpace, RestoredCheckpoint, Space};

/// A space opened again from a removal record with its PRs linked, a
/// workspace set up.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Reopened {
    pub space: Space,
    pub removed: RemovedSpace,
    pub warnings: Vec<String>,
    /// Its stopped agents stay saved for a later `shoal resume`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents_saved: bool,
    /// The restores of its stopped agents, once queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<Queued>,
}

/// The stopped agents, last sessions, stopped commands and failed launches
/// `shoal restore --discard-agent` discarded.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct DiscardedAgents {
    /// The executions of the stopped agents, last sessions and commands.
    pub discarded: Vec<ExecutionId>,
    /// The failed launches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launches: Vec<QueueEntry>,
    /// The spaces it left, as those of an offline machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<super::agents::Skipped>,
    pub failed: Vec<Failure>,
}

/// What `shoal restore` without a space picks among: the removed spaces,
/// workspaces first.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Restorable {
    pub removed: Vec<RemovedSpace>,
}

crate::output::one_of! {
    /// What `shoal restore` prints: the spaces it reopened or imported with
    /// the agents it resumed, the agents it discarded, a checkpoint it
    /// returned to, or what it picks among.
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
    }
}

outputs!(Reopened, DiscardedAgents, Restorable);
