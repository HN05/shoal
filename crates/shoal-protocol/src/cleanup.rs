//! Manual cleanup: what a request covers and what it removed, kept or emptied.
use crate::space_names::SpaceName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;

use crate::model::CleanupReason;

/// What a manual cleanup removed, or would remove in a dry run, and what it
/// kept.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct ManualCleanup {
    pub dry_run: bool,
    pub removed: Vec<String>,
    /// The IDs of the spaces `removed` names, in its order, since names
    /// repeat.
    #[serde(default)]
    pub removed_ids: Vec<SpaceId>,
    pub retained: Vec<Retained>,
    #[serde(default)]
    pub kept: Vec<Kept>,
    #[serde(default)]
    pub caches: Vec<CacheCleanup>,
}

/// Which items of one kind a cleanup request covers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    #[default]
    None,
    All,
    /// Spaces by ID, or the repositories whose caches to empty by name or
    /// ID.
    Only(Vec<String>),
}

/// What a cleanup request covers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Selection {
    #[serde(default)]
    pub spaces: Pick,
    #[serde(default)]
    pub caches: Pick,
    /// Only this repository's spaces and caches, by any repository selector.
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

/// One repository's shared caches on a cleanup request.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CacheCleanup {
    pub repository: String,
    pub repository_id: RepositoryId,
    #[serde(flatten)]
    pub emptying: Emptying,
}

/// What happened to one repository's shared caches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Emptying {
    /// The caches emptied, or that a dry run would empty.
    Emptied {
        caches: Vec<String>,
    },
    /// A tracked execution or the seed build of the repository is running.
    Busy {
        caches: Vec<String>,
    },
    Failed {
        error: String,
    },
}
