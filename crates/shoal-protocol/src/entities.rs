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

/// An entity that completes a selector: its selector as the caller types
/// it, and the name people know it by, such as a space's name or an
/// issue's title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Candidate {
    pub selector: Selector,
    pub name: String,
}

/// The members of a page of a set: at most `limit`, those after the member
/// `after` names, in the order [`Members`] lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Page {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Selector>,
}

/// A page of what one or more selectors name: each entity once, by kind,
/// then by owner, then newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Members {
    pub members: Vec<Resolved>,
    /// How many the selectors name in all.
    pub total: usize,
    /// The member after which the next page starts; none on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Selector>,
    /// Each source that listed only its newest members, whose older
    /// members the set may lack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}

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
    Item {
        url: ItemRef,
    },
    Thread {
        number: ItemNumber,
    },
    Approval {
        number: ItemNumber,
    },
    /// The post `number` of the thread `thread` names.
    ThreadPost {
        thread: ItemNumber,
        number: u32,
    },
    /// The post `number` of an issue or PR, whose body is the first.
    ItemPost {
        url: ItemRef,
        number: u32,
    },
    /// The review `number` of the workspace `workspace`, which that
    /// workspace's machine keeps.
    Review {
        workspace: SpaceId,
        number: u32,
    },
    /// The review `number` of a PR, in the order its forge lists them.
    PrReview {
        url: ItemRef,
        number: u32,
    },
}

impl Entity {
    /// Whether both are the same entity, which a new name leaves it.
    pub fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Space { id, .. }, Self::Space { id: other, .. }) => id == other,
            (Self::Machine { id, .. }, Self::Machine { id: other, .. }) => id == other,
            (Self::Repository { id, .. }, Self::Repository { id: other, .. }) => id == other,
            _ => self == other,
        }
    }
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
