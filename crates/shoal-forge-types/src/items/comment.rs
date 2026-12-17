use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::items::attach::Attachment;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CommentEdit {
    /// The post of the issue or PR, numbered as
    /// [`Details::number_posts`](crate::activity::view::Details::number_posts) does.
    pub post: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl CommentEdit {
    pub fn validate(&self) -> Result<()> {
        match &self.body {
            Some(body) => ensure!(
                !body.trim().is_empty() || !self.attachments.is_empty(),
                "the comment is empty"
            ),
            None => ensure!(
                !self.attachments.is_empty(),
                "nothing to change; pass a new body or an attachment"
            ),
        }
        Ok(())
    }
}
