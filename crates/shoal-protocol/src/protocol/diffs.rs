use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Lifetime, RepoTarget, Target};
use crate::{forge::items::reference::ItemInput, space_names::SpaceSelector};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiffMethod {
    DiffBase {
        workspace: SpaceSelector,
    },
    Conflicts {
        workspace: SpaceSelector,
        target: Option<String>,
    },
    /// The workspace's changes since its branch's fork point, as `git diff`
    /// writes them in its worktree, shown as `display` says: answered with
    /// [`super::Body::Diff`] frames as Git writes, the last with its exit
    /// code. It counts as no use of the workspace.
    Diff {
        workspace: SpaceSelector,
        #[serde(default)]
        display: crate::diffs::DiffDisplay,
    },
    /// The diff of the PR `item` names in the target repository, or of the
    /// space's linked PR, as its forge serves it, read on the machine that
    /// asks: answered with [`super::Body::Diff`] frames, the last
    /// [`crate::diffs::DiffOutput::Exited`] with 0, and then `ok`.
    PullDiff {
        #[serde(flatten)]
        target: RepoTarget,
        item: Option<ItemInput>,
    },
}

impl DiffMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::DiffBase { .. }
            | Self::Conflicts { .. }
            | Self::Diff { .. }
            | Self::PullDiff { .. } => true,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::DiffBase { .. }
            | Self::Conflicts { .. }
            | Self::Diff { .. }
            | Self::PullDiff { .. } => true,
        }
    }
}

impl DiffMethod {
    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::Diff { .. } => Lifetime::Open,
            Self::DiffBase { .. } | Self::Conflicts { .. } | Self::PullDiff { .. } => {
                Lifetime::Reply
            }
        }
    }

    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::DiffBase { .. } | Self::Conflicts { .. } => Forwarding::Online,
            Self::Diff { .. } => Forwarding::Streamed,
            Self::PullDiff { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::DiffBase { workspace }
            | Self::Conflicts { workspace, .. }
            | Self::Diff { workspace, .. } => Some(Target::Space(workspace)),
            Self::PullDiff { target, .. } => target.named_space().map(Target::Space),
        }
    }
}
