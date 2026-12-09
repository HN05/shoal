use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use super::ItemRole;
use crate::{list_status::ListStatus, space_names::SpaceName};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FoundSpace {
    pub id: SpaceId,
    pub number: SpaceNumber,
    pub name: SpaceName,
    pub machine: String,
    pub state: ListStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<ItemRole>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FoundSpaces {
    pub spaces: Vec<FoundSpace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreachable: Option<String>,
}
