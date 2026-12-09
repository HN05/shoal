//! The issue a workspace is assigned, and the other spaces that work it.
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_selectors::Selector;

use crate::{forge::items::reference::ItemRef, space_names::SpaceName};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Registration {
    pub url: crate::forge::items::reference::ItemRef,
    pub error: Option<String>,
    /// The other spaces that work the issue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<Worker>,
}

shoal_states::states!(
    #[derive(Default)]
    /// Whether assigning an issue goes ahead while other spaces work it.
    Claim {
        /// Refused, naming the other workers.
        #[default]
        Sole => "sole",
        /// Assigned beside them, which tells both sides.
        Shared => "shared",
    }
);

impl Claim {
    pub fn is_sole(&self) -> bool {
        *self == Self::Sole
    }

    /// The claim `--yes` asks for, where it is given.
    pub fn confirmed(yes: bool) -> Self {
        match yes {
            true => Self::Shared,
            false => Self::Sole,
        }
    }
}

/// A space that works an issue: it links the issue as assigned and is not
/// done. See `docs/design/links.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Worker {
    pub id: SpaceId,
    pub number: Option<SpaceNumber>,
    pub name: SpaceName,
    /// The joined machine that runs it, where that is not this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// Its assigned PRs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prs: Vec<ItemRef>,
}

/// As a refusal or an alert names it: `space s27 "Put agent sleep" (PR
/// <url>)`.
impl fmt::Display for Worker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("space ")?;
        if let Some(number) = self.number {
            write!(f, "{} ", Selector::from(number))?;
        }
        write!(f, "\"{}\"", self.name)?;
        if let Some(machine) = &self.machine {
            write!(f, " on {machine}")?;
        }
        match self.prs.as_slice() {
            [] => Ok(()),
            prs => {
                let prs: Vec<_> = prs.iter().map(ItemRef::to_string).collect();
                write!(f, " (PR {})", prs.join(", "))
            }
        }
    }
}
