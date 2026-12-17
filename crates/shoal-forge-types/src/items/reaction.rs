pub mod allowed;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReactionChange {
    /// The post of the issue or PR, numbered as
    /// [`Details::number_posts`](crate::activity::view::Details::number_posts)
    /// does: 1 for the item itself.
    pub post: u32,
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
