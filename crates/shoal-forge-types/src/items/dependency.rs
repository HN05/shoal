use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::items::{
    link::LinkKind,
    reference::{ItemInput, ItemRef},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub blocker: ItemRef,
    pub open: bool,
    /// GitHub's ID of the blocking issue, or GitLab's ID of the link, which
    /// removing the dependency takes.
    pub id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    Added,
    Existing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unrecordable {
    Forge,
    OtherForge,
    Kind(LinkKind),
    Disabled,
    Plan,
    CrossRepository,
}

impl fmt::Display for Unrecordable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forge => f.write_str("the forge records no issue dependencies"),
            Self::OtherForge => f.write_str("the blocker is on another forge"),
            Self::Kind(kind) => write!(f, "the forge records no {} as a blocker", kind.noun()),
            Self::Disabled => f.write_str("the repository has issue dependencies turned off"),
            Self::Plan => f.write_str("the forge's plan lacks blocking links"),
            Self::CrossRepository => {
                f.write_str("the forge refuses dependencies on another repository's items")
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct BlockerChanges {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<ItemInput>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<ItemInput>,
}

impl BlockerChanges {
    pub fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueBlocker {
    pub blocker: ItemRef,
    #[serde(flatten)]
    pub change: BlockerChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BlockerChange {
    Dependency,
    Existing,
    Line { reason: Unrecordable },
    Removed { dependency: bool, line: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueBlockers {
    pub issue: ItemRef,
    pub blockers: Vec<IssueBlocker>,
}

pub fn blocker_lines(blockers: &[IssueBlocker]) -> Vec<String> {
    (blockers.iter())
        .map(|changed| format!("- {}: {}", changed.blocker, done(&changed.change)))
        .collect()
}

fn done(change: &BlockerChange) -> String {
    match change {
        BlockerChange::Dependency => "recorded as a dependency".to_owned(),
        BlockerChange::Existing => "already recorded as a dependency".to_owned(),
        BlockerChange::Line { reason } => {
            format!("listed in the Blocked by section, since {reason}")
        }
        BlockerChange::Removed {
            dependency: false,
            line: false,
        } => "not recorded as a blocker".to_owned(),
        BlockerChange::Removed { dependency, line } => {
            let removed = match (dependency, line) {
                (true, true) => "dependency and line",
                (true, false) => "dependency",
                (false, _) => "line",
            };
            format!("removed its {removed}")
        }
    }
}

#[cfg(test)]
mod tests;
