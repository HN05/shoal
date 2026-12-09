//! What a selector resolves to: the entity it names, with its selector as
//! the reader reads it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Selector;

use crate::forge::items::reference::ItemRef;
use crate::item_numbers::ItemNumber;
use crate::space_names::SpaceName;

/// The entity a selector names, with its selector as the reader reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Resolved {
    pub selector: Selector,
    pub entity: Entity,
}

/// One entity a selector names, by what selects it for every request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Entity {
    Space {
        id: SpaceId,
        name: SpaceName,
    },
    Machine {
        id: MemberId,
        name: String,
    },
    Repository {
        id: RepositoryId,
        name: String,
    },
    Alert {
        number: u64,
    },
    /// An issue, PR or CI run, by its URL.
    Item {
        url: ItemRef,
    },
    Thread {
        number: ItemNumber,
    },
    Approval {
        number: ItemNumber,
    },
}

/// How text names the `kind` item `input` names: its selector without its
/// repository, such as `i42`, or its URL.
pub fn item_text(
    kind: crate::forge::items::link::LinkKind,
    input: &crate::forge::items::reference::ItemInput,
) -> String {
    use crate::forge::items::{link::LinkKind, reference::ItemInput};
    let ItemInput::Number(number) = input else {
        return input.to_string();
    };
    let item = shoal_selectors::RepositoryItem {
        repository: None,
        number: *number,
    };
    match kind {
        LinkKind::Issue => Selector::Issue(item),
        LinkKind::Pr => Selector::Pr(item),
        LinkKind::Ci => Selector::Ci(item),
    }
    .to_string()
}
