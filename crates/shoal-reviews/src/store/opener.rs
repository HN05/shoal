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
}

impl Opener<'_> {
    pub(super) fn kind(&self) -> OpenerKind {
        match self {
            Self::Reviewer { .. } => OpenerKind::Reviewer,
            Self::User => OpenerKind::User,
            Self::Space(_) => OpenerKind::Space,
        }
    }

    pub(super) fn space(&self) -> SpaceId {
        match self {
            Self::Reviewer { space, .. } | Self::Space(space) => (*space).clone(),
            Self::User => SpaceId::root(),
        }
    }

    pub(super) fn agent(&self) -> Option<&Agent> {
        match self {
            Self::Reviewer { agent, .. } => Some(agent),
            Self::User | Self::Space(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum OpenerKind {
    Reviewer,
    User,
    Space,
}

impl OpenerKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Reviewer => "reviewer",
            Self::User => "user",
            Self::Space => "space",
        }
    }
}
