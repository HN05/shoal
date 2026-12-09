use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::{BranchName, CommitId};

use crate::{
    forge::items::action::MergeMethod,
    item_numbers::ItemNumber,
    model::{SpaceLinks, SpaceRef},
    space_names::SpaceSelector,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Absorb {
    pub space: SpaceSelector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<SpaceSelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<MergeMethod>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discard_uncommitted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Absorbed {
    pub space: SpaceRef,
    pub into: SpaceRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<AbsorbedCode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discarded: bool,
    pub links: SpaceLinks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<ItemNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SpaceRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub withdrawn: Vec<ItemNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AbsorbedCode {
    pub branch: BranchName,
    pub into: BranchName,
    pub method: MergeMethod,
    pub commit: CommitId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<String>,
    pub updated: bool,
}
