//! The one sequence of space numbers across a hub's machines.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use crate::time::UnixTime;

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
    /// When the hub answered, by its clock, which the machine's next
    /// report sends back.
    pub answered_at: UnixTime,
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
