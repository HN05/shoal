use super::{Forwarding, Target};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
    PlanMergedBranchDeletion {
        #[serde(flatten)]
        target: super::RepoTarget,
    },
    DeleteForgeBranches {
        #[serde(flatten)]
        target: super::RepoTarget,
        deletion: crate::branches::BranchDeletion,
    },
}

impl BranchMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListForgeBranches { .. } | Self::PlanMergedBranchDeletion { .. } => true,
            Self::DeleteForgeBranches { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListForgeBranches { .. } | Self::PlanMergedBranchDeletion { .. } => true,
            Self::DeleteForgeBranches { .. } => false,
        }
    }
}

impl BranchMethod {
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::ListForgeBranches { .. }
            | Self::PlanMergedBranchDeletion { .. }
            | Self::DeleteForgeBranches { .. } => Forwarding::Online,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::ListForgeBranches { target, .. }
            | Self::PlanMergedBranchDeletion { target }
            | Self::DeleteForgeBranches { target, .. } => target.named_space().map(Target::Space),
        }
    }
}
