use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    repository_ids::{RepositoryId, RepositoryNumber},
    space_ids::{SpaceId, SpaceNumber},
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Numbering {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refresh_completions: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepted_restores: Vec<SpaceId>,
    pub notice_floor: u64,
    pub reservations: super::notices::Reservations,
    /// The numbers the machine gives its new spaces, smallest first.
    pub spares: Vec<SpaceNumber>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renumbered: Vec<Renumbering>,
    /// The numbers the machine holds without a space whose number another
    /// machine's space held first, each with the number it takes instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reserved: Vec<ReservedRenumbering>,
    /// The hub's revision of this answer, which the machine's next report
    /// sends back.
    pub answered_in: Revision,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<RepositoryNumbering>,
    #[serde(default)]
    pub worktrees: super::worktrees::WorktreeNumbering,
}

/// A point in the order of the hub's claims and answers, which only grows
/// as each commits, whatever the hub's clock does.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct Revision(u64);

impl Revision {
    pub fn new(revision: u64) -> Self {
        Self(revision)
    }

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryNumbering {
    pub repository: RepositoryId,
    pub number: RepositoryNumber,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Renumbering {
    pub space: SpaceId,
    pub number: SpaceNumber,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReservedRenumbering {
    pub from: SpaceNumber,
    pub to: SpaceNumber,
}
