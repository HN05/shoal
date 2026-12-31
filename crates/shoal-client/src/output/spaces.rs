use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::{
    hub::directory::Listed,
    model::{Completion, Space, Updated},
    priority::Priority,
};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListedSpace {
    #[serde(flatten)]
    pub space: ListedOn,
    pub controls: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[expect(clippy::large_enum_variant, reason = "a listing holds a few spaces")]
pub enum ListedOn {
    Elsewhere(Listed),
    Here(Space),
}

impl ListedOn {
    pub fn id(&self) -> &SpaceId {
        match self {
            Self::Elsewhere(listed) => &listed.space.id,
            Self::Here(space) => &space.id,
        }
    }
}

pub fn marked_done(completion: &Completion) -> String {
    let marked = if completion.integrated {
        "Assignment marked done; integrated elsewhere"
    } else {
        "Assignment marked done"
    };
    if completion.cleanup {
        format!(
            "{marked}; cleanup requested. Its agent and tracked commands may stop and the space may be removed."
        )
    } else {
        format!("{marked}; no cleanup requested.")
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Withdrawn {
    pub withdrawn: Completion,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Revoked {
    pub revoked: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Environment {
    Revoked(Revoked),
    Exported(BTreeMap<String, String>),
}

impl From<Revoked> for Environment {
    fn from(revoked: Revoked) -> Self {
        Self::Revoked(revoked)
    }
}

impl From<BTreeMap<String, String>> for Environment {
    fn from(values: BTreeMap<String, String>) -> Self {
        Self::Exported(values)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartedBeside {
    pub space: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<shoal_protocol::agent::Agent>,
}

crate::output::one_of! {
    pub enum Set {
        Labels(shoal_protocol::labels::Report),
        Space(SpaceEdit),
        Spaces(SpaceEdits),
        Asked(()),
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceEdit {
    pub id: SpaceId,
    pub number: shoal_ids::space_ids::SpaceNumber,
    pub name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
}

impl SpaceEdit {
    pub fn new(updated: Updated, priority: Option<Priority>) -> Self {
        match updated {
            Updated::Space(updated) => Self {
                id: updated.space.id,
                number: updated.space.number,
                name: updated.space.name,
                previous_name: updated.previous_name,
                priority,
            },
            Updated::Pooled(pooled) => Self {
                id: pooled.space.space.id,
                number: pooled.space.space.number,
                name: pooled.space.space.name,
                previous_name: pooled.previous_name,
                priority,
            },
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceEdits {
    pub set: Vec<SpaceEdit>,
    pub failed: Vec<super::batch::Failure>,
}

crate::output::one_of! {
    pub enum Done {
        Withdrawn(Withdrawn),
        Recorded(Completion),
    }
}
