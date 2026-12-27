use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::space_names::SpaceSelector;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergingMethod {
    MergePath {
        space: SpaceSelector,
    },
    /// What merging the workspace into the default branch by `method`,
    /// with a squash's `message`, does, after the checks the merge makes
    /// before it changes anything; `push` says whether the merge pushes the
    /// default branch afterwards, else `[merge] push` there.
    PreviewMerge {
        workspace: SpaceSelector,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        push: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<crate::forge::items::action::MergeMethod>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// Merge a worktree's branch into another's, in that worktree, and bring
    /// its uncommitted files along, answered with
    /// [`super::Body::MergedWorktree`].
    MergeWorktrees(Box<crate::model::WorktreeMerge>),
}

impl MergingMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::MergePath { .. } => true,
            Self::PreviewMerge { .. } | Self::MergeWorktrees(_) => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::MergePath { .. } | Self::PreviewMerge { .. } => true,
            Self::MergeWorktrees(_) => false,
        }
    }
}

impl MergingMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::MergePath { .. } | Self::PreviewMerge { .. } => Forwarding::Online,
            Self::MergeWorktrees(_) => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::MergePath { space } => Some(Target::Space(space)),
            Self::PreviewMerge { workspace, .. } => Some(Target::Space(workspace)),
            // The worktrees lie on this machine, outside every space.
            Self::MergeWorktrees(_) => None,
        }
    }
}
