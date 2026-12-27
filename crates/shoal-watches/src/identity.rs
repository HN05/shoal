use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;

/// An entity by what stays its own: another that takes over its number
/// later is not it, and it stays itself under a new number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Identity {
    Space {
        id: SpaceId,
    },
    Machine {
        id: MemberId,
    },
    Repository {
        id: RepositoryId,
    },
    /// By its place among the alerts of its machine, since a hub gives its
    /// number again.
    Alert {
        seq: i64,
    },
    Item {
        url: ItemRef,
    },
    /// The thread `number` of the space `space`.
    Thread {
        space: SpaceId,
        number: u32,
    },
    Approval {
        space: SpaceId,
        number: u32,
    },
    ThreadPost {
        space: SpaceId,
        thread: u32,
        number: u32,
    },
    ItemPost {
        url: ItemRef,
        number: u32,
    },
    Review {
        workspace: SpaceId,
        number: u32,
    },
    PrReview {
        url: ItemRef,
        number: u32,
    },
}

impl Identity {
    /// Whether another machine knows it by another identity, if at all.
    pub(crate) fn is_of_one_machine(&self) -> bool {
        matches!(self, Self::Alert { .. } | Self::Repository { .. })
    }

    /// The space whose readers alone may read it.
    pub fn space(&self) -> Option<&SpaceId> {
        match self {
            Self::Space { id } => Some(id),
            Self::Thread { space, .. }
            | Self::Approval { space, .. }
            | Self::ThreadPost { space, .. } => Some(space),
            Self::Review { workspace, .. } => Some(workspace),
            Self::Machine { .. }
            | Self::Repository { .. }
            | Self::Alert { .. }
            | Self::Item { .. }
            | Self::ItemPost { .. }
            | Self::PrReview { .. } => None,
        }
    }
}

/// What its records are keyed by.
impl fmt::Display for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Space { id } => write!(f, "space {}", id.as_str()),
            Self::Machine { id } => write!(f, "machine {}", id.as_str()),
            Self::Repository { id } => write!(f, "repository {}", id.as_str()),
            Self::Alert { seq } => write!(f, "alert {seq}"),
            Self::Item { url } => write!(f, "item {}", url.identity()),
            Self::Thread { space, number } => write!(f, "thread {} {number}", space.as_str()),
            Self::Approval { space, number } => write!(f, "approval {} {number}", space.as_str()),
            Self::ThreadPost {
                space,
                thread,
                number,
            } => write!(f, "post {} {thread} {number}", space.as_str()),
            Self::ItemPost { url, number } => write!(f, "post {} {number}", url.identity()),
            Self::Review { workspace, number } => {
                write!(f, "review {} {number}", workspace.as_str())
            }
            Self::PrReview { url, number } => write!(f, "review {} {number}", url.identity()),
        }
    }
}
