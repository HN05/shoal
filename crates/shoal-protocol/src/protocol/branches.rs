use super::{Forwarding, Target};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::BranchName;

/// Requests about the branches on the forge of the target repository.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BranchMethod {
    /// The branches, with what decides whether each can go, answered in one
    /// or more `forge_branches` frames and then `ok`; with `merged`, only
    /// those the default branch is known to have the changes of, or to
    /// lack them.
    ListForgeBranches {
        #[serde(flatten)]
        target: super::RepoTarget,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        merged: Option<bool>,
    },
    /// Delete `branches` on the forge, each at the commit it points to, or
    /// none when one is refused, answered in one or more `deleted_branches`
    /// frames and then `ok`; `force` deletes those whose changes the
    /// default branch lacks.
    DeleteForgeBranches {
        #[serde(flatten)]
        target: super::RepoTarget,
        branches: Vec<BranchName>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
}

impl BranchMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListForgeBranches { .. } => true,
            Self::DeleteForgeBranches { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListForgeBranches { .. } => true,
            Self::DeleteForgeBranches { .. } => false,
        }
    }
}

impl BranchMethod {
    /// Each asks the forge of the space's repository.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ListForgeBranches { .. } | Self::DeleteForgeBranches { .. } => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ListForgeBranches { target, .. } | Self::DeleteForgeBranches { target, .. } => {
                target.named_space().map(Target::Space)
            }
        }
    }
}
