//! What commands that act on any space, a workspace or a chat, print.
use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceName;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use shoal_protocol::{
    hub::directory::Listed,
    model::{Completion, Space},
};

/// A space `shoal list` prints, which the caller reads, and whether it
/// controls it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListedSpace {
    #[serde(flatten)]
    pub space: ListedOn,
    pub controls: bool,
}

/// A listed space: this machine's, or another joined machine's as that
/// machine last reported it, which names it.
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

/// What recording a workspace's work as done says it did.
pub fn workspace_done(completion: &Completion) -> String {
    let marked = if completion.integrated {
        "Assignment marked done; integrated elsewhere"
    } else {
        "Assignment marked done"
    };
    if completion.cleanup {
        format!(
            "{marked}; cleanup requested. Tracked commands may stop and the workspace may be removed."
        )
    } else {
        format!("{marked}; no cleanup requested.")
    }
}

/// A recorded completion, withdrawn.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Withdrawn {
    pub withdrawn: Completion,
}

/// Whether an exported environment's scope was revoked.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Revoked {
    pub revoked: bool,
}

/// What `shoal internal env` prints: the environment it exports, or that it
/// revoked an exported environment's scope.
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

/// A start handed to a place beside the caller's terminal, which opens the
/// workspace and starts its agent there.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartedBeside {
    /// The name of the space whose agent or shell starts beside.
    pub space: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<shoal_protocol::agent::Agent>,
}

crate::output::one_of! {
    /// What `shoal rename` prints: the renamed space, or nothing once it
    /// asked the space's agent to choose its name.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Renamed {
        Space(Space),
        Asked(()),
        Pooled(shoal_protocol::model::PooledEntry),
    }
}

crate::output::one_of! {
    /// What `shoal done` prints: the completion it recorded, or the one it
    /// withdrew.
    pub enum Done {
        Withdrawn(Withdrawn),
        Recorded(Completion),
    }
}
