use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::numbers::CommentId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Thread {
    pub first: CommentId,
    pub replies: usize,
    pub resolved: Option<bool>,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The GraphQL node its resolution mutations take.
    GitHub {
        node: String,
    },
    GitLab {
        discussion: String,
    },
    Bitbucket,
    /// A reply is a comment of the thread's review on the first comment's
    /// lines: `line` starts them, negative on the old side.
    Forgejo {
        review: u64,
        path: String,
        line: i64,
        extra_lines: i64,
    },
}
