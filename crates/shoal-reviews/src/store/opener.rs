use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::agent::Agent;

pub(crate) enum Opener<'a> {
    Reviewer {
        space: &'a SpaceId,
        agent: &'a Agent,
    },
    User,
    Space(&'a SpaceId),
    /// Someone on the forge, whose review Shoal imports.
    Forge(&'a StoredForge),
}

impl Opener<'_> {
    pub(super) fn kind(&self) -> OpenerKind {
        match self {
            Self::Reviewer { .. } => OpenerKind::Reviewer,
            Self::User => OpenerKind::User,
            Self::Space(_) => OpenerKind::Space,
            Self::Forge(_) => OpenerKind::Forge,
        }
    }

    pub(super) fn space(&self) -> SpaceId {
        match self {
            Self::Reviewer { space, .. } | Self::Space(space) => (*space).clone(),
            Self::User | Self::Forge(_) => SpaceId::root(),
        }
    }

    pub(super) fn agent(&self) -> Option<&Agent> {
        match self {
            Self::Reviewer { agent, .. } => Some(agent),
            Self::User | Self::Space(_) | Self::Forge(_) => None,
        }
    }

    /// Who wrote a review imported from the forge, none for any other.
    pub(super) fn forge(&self) -> Option<StoredForge> {
        match self {
            Self::Forge(forge) => Some((*forge).clone()),
            Self::Reviewer { .. } | Self::User | Self::Space(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OpenerKind {
    Reviewer,
    User,
    Space,
    Forge,
}

/// Who wrote a review on the forge that Shoal imported, and the key that
/// tells it from the PR's other forge reviews.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredForge {
    pub login: String,
    /// Whether `login` is the user's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user: bool,
    pub key: String,
}

impl OpenerKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Reviewer => "reviewer",
            Self::User => "user",
            Self::Space => "space",
            Self::Forge => "forge",
        }
    }
}
