pub mod reviewers;
pub mod thread;

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;
use shoal_states::states;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewReview {
    pub verdict: ReviewVerdict,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<LineComment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
}

states!(ReviewVerdict {
    Comment => "comment",
    Approve => "approve",
    RequestChanges => "request_changes",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LineComment {
    pub path: String,
    pub line: u64,
    #[serde(default)]
    pub side: Side,
    pub body: String,
}

impl std::fmt::Display for LineComment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.path, self.line)?;
        if self.side == Side::Old {
            f.write_str(" (old)")?;
        }
        Ok(())
    }
}

impl NewReview {
    pub fn has_verdict(&self) -> bool {
        self.verdict != ReviewVerdict::Comment
    }

    pub fn validate(&self) -> Result<()> {
        let body = !self.body.trim().is_empty();
        if self.verdict == ReviewVerdict::RequestChanges {
            ensure!(body, "a review that requests changes needs a body");
        } else {
            ensure!(
                body || !self.comments.is_empty(),
                "a review needs a body, a line comment or both"
            );
        }
        for comment in &self.comments {
            ensure!(!comment.path.is_empty(), "a line comment has no path");
            ensure!(comment.line > 0, "{comment}: lines count from 1");
            ensure!(
                !comment.body.trim().is_empty(),
                "the line comment on {comment} is empty"
            );
        }
        Ok(())
    }
}

states!(
    #[derive(Default)]
    Side {
        #[default]
        New => "new",
        Old => "old",
    }
);

#[cfg(test)]
mod tests;
