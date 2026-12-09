//! The space each mode starts and the label that calls for it, which a
//! start on another machine reads of that machine's modes.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Each mode by name, with the space it starts, its weight and its label.
pub type ModeShapes = BTreeMap<String, ModeShape>;

/// The space a mode starts: with a worktree or without, a worktree on a
/// branch or at a commit, and in a repository or without one;
/// how its agent takes the machine's capacity; with the forge label of the
/// issues and PRs a launch without a mode starts in it, if it has one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModeShape {
    pub worktree: bool,
    /// Whether a new worktree of the mode is on a branch, rather than at a
    /// commit without setup.
    pub branch: bool,
    pub repository: bool,
    pub weight: crate::placement::snapshot::Weight,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}
