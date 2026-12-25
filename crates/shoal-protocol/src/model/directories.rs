//! Where `shoal cd` takes a space or a shell.
use crate::space_names::SpaceName;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceNumber;
use std::path::PathBuf;

use super::{WorktreeRef, WorktreeSelector};

/// A directory `shoal cd` enters: a worktree, or a repository's checkout,
/// that of the caller's space without a repository.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryTarget {
    Worktree(WorktreeSelector),
    Checkout(Option<crate::repository::Selector>),
    /// Where the caller's space worked before its last directory change.
    Previous,
}

/// What `shoal cd` does for its caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryChange {
    /// The agent that asked runs in the space `name`, which moves into
    /// `worktree`, or without one into its repository's checkout, once the
    /// agent's turn ends.
    Moves {
        number: SpaceNumber,
        name: SpaceName,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<WorktreeRef>,
    },
    /// The caller enters the directory at `path`.
    Enters { path: PathBuf },
}
