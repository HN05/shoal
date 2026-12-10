//! An issue's "blocked by" dependencies, as a forge records them, why a
//! forge cannot record one, and what a change of an issue's blockers did.
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::items::{
    link::LinkKind,
    reference::{ItemInput, ItemRef},
};

/// An item the forge records as blocking an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    pub blocker: ItemRef,
    pub open: bool,
    /// The forge's ID for the record, which removing it takes where the
    /// blocker's reference is not enough: GitHub's ID of the blocking issue,
    /// GitLab's ID of the link.
    pub id: Option<u64>,
}

/// How an added dependency came to be recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    /// The request recorded it.
    Added,
    /// The forge recorded it already, so someone else may have written it.
    Existing,
}

/// Why the forge cannot record that an item blocks an issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unrecordable {
    /// The forge records no dependencies between items.
    Forge,
    /// The blocker is on another forge, which no dependency reaches.
    OtherForge,
    /// The forge records no item of this kind as a blocker, such as a PR on
    /// GitHub.
    Kind(LinkKind),
    /// The repository has dependencies, or the issues they join, turned
    /// off.
    Disabled,
    /// The forge's plan lacks blocking links, as GitLab Free does.
    Plan,
    /// The forge refuses a dependency on another repository's item.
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

/// The issues and PRs an issue gains and loses as blockers.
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

/// What a change did to one blocker of an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueBlocker {
    pub blocker: ItemRef,
    #[serde(flatten)]
    pub change: BlockerChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum BlockerChange {
    /// Recorded as a dependency of the issue.
    Dependency,
    /// The forge recorded the dependency already.
    Existing,
    /// Listed in the issue's "Blocked by" section, since no dependency can
    /// record it.
    Line { reason: Unrecordable },
    /// Its dependency, its line, or both, removed; neither where the issue
    /// recorded neither.
    Removed { dependency: bool, line: bool },
}

/// What a change of an issue's blockers did to each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueBlockers {
    pub issue: ItemRef,
    pub blockers: Vec<IssueBlocker>,
}
