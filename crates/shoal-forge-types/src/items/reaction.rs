pub mod allowed;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::numbers::CommentId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReactionChange {
    pub comment: Option<CommentId>,
    pub content: String,
    pub remove: bool,
}

impl ReactionChange {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.content.is_empty() && !self.content.contains(char::is_whitespace),
            "name the reaction, such as +1 or heart"
        );
        Ok(())
    }
}

/// `content` is GitHub's name for the reaction, or GitLab's for an emoji
/// GitHub has no reaction for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Reaction {
    pub content: String,
    pub count: u64,
    pub reacted: bool,
}
