use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct DiffBase {
    pub workspace_id: SpaceId,
    pub commit: CommitId,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::hub::Machine>,
    pub run: DiffRun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiffRun {
    /// As a command of the workspace, which counts as its use.
    Command,
    /// As a plain process that only reads the worktree.
    Read,
}

impl DiffRun {
    /// A caller whose own space has no worktree, such as one that
    /// coordinates, only looks at the worktrees of others.
    pub fn of(has_worktree: bool, controls: bool) -> Self {
        match has_worktree && controls {
            true => Self::Command,
            false => Self::Read,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ConflictCheck {
    pub workspace_id: SpaceId,
    pub target: String,
    pub target_commit: CommitId,
    pub head: CommitId,
    pub conflicts: bool,
    pub files: Vec<String>,
    /// The repository's sensitive paths that HEAD and the target both
    /// changed since their merge base, even where their changes merge.
    pub changed_on_both_sides: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChangedOnBothSides {
    pub target: String,
    pub target_commit: CommitId,
    pub head: CommitId,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MergeWarning {
    pub subject: String,
    pub target: String,
    pub files: Vec<String>,
    /// The URL of the PR the warning is about, so the merge the user
    /// confirms is of that PR; none for a branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<crate::forge::items::reference::ItemRef>,
}

/// The warning a user confirmed before merging a PR, `None` when the merge
/// warned about nothing, which the merge must still have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConfirmedWarning {
    pub warning: Option<MergeWarning>,
}

impl std::fmt::Display for MergeWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (subject, target) = (&self.subject, &self.target);
        let files = self.files.join(", ");
        write!(
            f,
            "Sensitive files changed on both sides by {subject} and {target}: {files}"
        )
    }
}

impl ConflictCheck {
    pub fn clean(&self) -> bool {
        !self.conflicts && self.changed_on_both_sides.is_empty()
    }

    /// Clear what the check found, once the target has HEAD's work and
    /// nothing is left to merge.
    pub fn settle(&mut self) {
        self.conflicts = false;
        self.files.clear();
        self.changed_on_both_sides.clear();
    }
}

#[cfg(test)]
mod tests;
