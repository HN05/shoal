use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_refs::{BranchName, CommitId};
use shoal_states::states;

use crate::{
    forge::{branches::ForgeBranch, numbers::PullNumber},
    space_names::SpaceName,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedBranch {
    #[serde(flatten)]
    pub branch: ForgeBranch,
    pub default: bool,
    pub merged: Option<bool>,
    pub open_prs: Vec<PullNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<BranchSpace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BranchSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub state: SpaceWork,
}

states!(
    SpaceWork: Variants {
        Active => "active",
        Done => "done",
        Merged => "merged",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeletedBranch {
    pub name: BranchName,
    pub head: CommitId,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BranchDeletion {
    Named {
        branches: Vec<BranchName>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    Merged(BranchPlanDigest),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BranchPlanDigest(String);

impl BranchPlanDigest {
    pub fn of(plan: &[crate::model::BranchTarget]) -> anyhow::Result<Self> {
        use sha2::Digest as _;
        let bytes = crate::encoding::encode(plan)?;
        Ok(Self(hex::encode(sha2::Sha256::digest(bytes))))
    }
}
