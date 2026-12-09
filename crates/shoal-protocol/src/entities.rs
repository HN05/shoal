use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Selector;

use crate::forge::items::reference::ItemRef;
use crate::item_numbers::ItemNumber;
use crate::space_names::SpaceName;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Resolved {
    pub selector: Selector,
    pub entity: Entity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Entity {
    Space { id: SpaceId, name: SpaceName },
    Machine { id: MemberId, name: String },
    Repository { id: RepositoryId, name: String },
    Alert { number: u64 },
    Item { url: ItemRef },
    Thread { number: ItemNumber },
    Approval { number: ItemNumber },
}

pub fn item_text(
    kind: crate::forge::items::link::LinkKind,
    input: &crate::forge::items::reference::ItemInput,
) -> String {
    use crate::forge::items::reference::ItemInput;
    match input {
        ItemInput::Number(number) => kind.selector(*number).to_string(),
        input => input.to_string(),
    }
}
