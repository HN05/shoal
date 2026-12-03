//! The spaces `shoal status` finds by an issue, PR or CI run of their own
//! work, or by a resource they hold.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use super::ItemRole;
use crate::{list_status::ListStatus, space_names::SpaceName};

/// A space a lookup found, on any machine of the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    /// The name of the machine that runs it.
    pub machine: String,
    pub state: ListStatus,
    /// What the item is to its work; none for a workspace that holds a
    /// resource.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<ItemRole>,
}

/// The spaces a lookup found, the assigned ones first.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FoundSpaces {
    pub spaces: Vec<FoundSpace>,
    /// Why the hub could not be asked, which leaves the other machines'
    /// spaces out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreachable: Option<String>,
}
