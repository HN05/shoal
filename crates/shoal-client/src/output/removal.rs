use shoal_protocol::space_names::SpaceName;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::output::{batch::Failure, one_of};
use shoal_protocol::removal::RemovalResult;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Removed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceName>,
    #[serde(flatten)]
    pub removal: Option<RemovalResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<BackgroundRemoval>,
    /// Git no longer knew its worktree, so the removal deleted what was
    /// left of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disowned: bool,
}

impl Removed {
    pub fn children(&self) -> &[SpaceName] {
        match (&self.removal, &self.background) {
            (Some(removal), _) => &removal.children,
            (None, Some(background)) => &background.children,
            (None, None) => &[],
        }
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct BackgroundRemoval {
    pub children: Vec<SpaceName>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Removals {
    pub removed: Vec<Removed>,
    pub failed: Vec<Failure>,
}

one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Removal {
        Several(Removals),
        // Before a removal, whose every field may be absent.
        Dequeued(shoal_protocol::model::QueueEntry),
        One(Removed),
    }
}
