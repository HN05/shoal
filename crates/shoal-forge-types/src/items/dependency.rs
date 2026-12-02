//! An issue's "blocked by" dependencies, as a forge records them, and why
//! a forge cannot record one.
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::items::{link::LinkKind, reference::ItemRef};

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
