use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    item_numbers::ItemNumber,
    model::{Access, SpaceLinks, SpaceRef, WorktreeHold, WorktreeRef},
    space_names::SpaceSelector,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Absorb {
    pub space: SpaceSelector,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<SpaceSelector>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Absorbed {
    pub space: SpaceRef,
    pub into: SpaceRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktrees: Vec<MovedAccess>,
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

/// An access that moved, as the space that took it has it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MovedAccess {
    pub worktree: WorktreeRef,
    pub access: Access,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<WorktreeHold>,
}

impl MovedAccess {
    /// `w12 on fix-login (write, held)`.
    pub fn described(&self) -> String {
        let WorktreeRef { number, branch, .. } = &self.worktree;
        let on = (branch.as_ref()).map_or_else(String::new, |branch| format!(" on {branch}"));
        let held = if self.hold.is_some() { ", held" } else { "" };
        format!("w{number}{on} ({}{held})", self.access)
    }
}
