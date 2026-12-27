use crate::space_names::SpaceName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;

use crate::model::{CleanupReason, ListedWorktree};

pub mod machine;

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct ManualCleanup {
    pub dry_run: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Box<machine::Recovery>>,
    pub removed: Vec<String>,
    #[serde(default)]
    pub removed_ids: Vec<SpaceId>,
    pub retained: Vec<Retained>,
    #[serde(default)]
    pub kept: Vec<Kept>,
    /// The worktrees no space would work in, which holds keep, each with the
    /// spaces that hold it. A dry run lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktrees: Vec<ListedWorktree>,
    #[serde(default)]
    pub caches: Vec<CacheCleanup>,
    #[serde(default)]
    pub outputs: Vec<OutputCleanup>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    #[default]
    None,
    All,
    Only(Vec<String>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Selection {
    #[serde(default)]
    pub spaces: Pick,
    #[serde(default)]
    pub caches: Pick,
    #[serde(default)]
    pub outputs: Pick,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Retained {
    pub space: SpaceName,
    pub error: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub space: SpaceName,
    pub reason: CleanupReason,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CacheCleanup {
    pub repository: String,
    pub repository_id: RepositoryId,
    #[serde(flatten)]
    pub emptying: Emptying,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Emptying {
    Emptied { caches: Vec<String> },
    Busy { caches: Vec<String> },
    Failed { error: String },
}

/// The reset of one copy cache's outputs in a space, or why none applies.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct OutputCleanup {
    pub id: SpaceId,
    pub space: SpaceName,
    /// None where the space has no copy cache to reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache: Option<String>,
    pub outcome: OutputOutcome,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutputOutcome {
    Reset { bytes: u64 },
    Skipped(OutputSkip),
    Failed(String),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutputSkip {
    Execution(String),
    NoSnapshot,
    Settings(Vec<String>),
    DependencyInput(String),
    Tracked(String),
    Filesystem(String),
    NothingToGain,
    NoWorktree,
    NotReady,
}

impl Selection {
    pub fn outputs_only(&self) -> bool {
        self.spaces == Pick::None && self.caches == Pick::None && self.outputs != Pick::None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CachePlan {
    pub path: std::path::PathBuf,
    pub device: u64,
    pub inodes: std::collections::BTreeMap<String, u64>,
}

/// Each space's copy caches whose outputs a reset replaces.
pub type OutputTargets = std::collections::BTreeMap<SpaceId, Vec<OutputTarget>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OutputTarget {
    pub worktree: shoal_ids::worktree_ids::WorktreeId,
    pub path: std::path::PathBuf,
    pub device: u64,
    pub cache: String,
    pub outputs: Vec<String>,
}
