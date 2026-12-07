//! The sequences of space and repository numbers across a hub's machines.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    repository_ids::{RepositoryId, RepositoryNumber},
    space_ids::{SpaceId, SpaceNumber},
};

/// The numbers the hub keeps for a machine, which it answers each of the
/// machine's reports with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Numbering {
    /// The numbers the machine gives its new spaces, smallest first.
    pub spares: Vec<SpaceNumber>,
    /// The machine's spaces whose number another machine's space held
    /// first, each with the number it takes instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renumbered: Vec<Renumbering>,
    /// The numbers the machine holds without a space whose number another
    /// machine's space held first, each with the number it takes instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reserved: Vec<ReservedRenumbering>,
    /// The hub's revision of this answer, which the machine's next report
    /// sends back.
    pub answered_in: Revision,
    /// The number of each of the machine's repositories the hub numbers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<RepositoryNumbering>,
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

    /// The revision after this one.
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// The number the hub gives the machine's repository `repository`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryNumbering {
    pub repository: RepositoryId,
    pub number: RepositoryNumber,
}

/// The number the space `space` takes instead of one another machine's
/// space held first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Renumbering {
    pub space: SpaceId,
    pub number: SpaceNumber,
}

/// The number `to` that the machine's number `from`, which it holds without
/// a space, takes instead of one another machine's space held first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReservedRenumbering {
    pub from: SpaceNumber,
    pub to: SpaceNumber,
}
