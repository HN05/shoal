use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shoal_refs::{BranchName, CommitId};

use crate::{
    activity::status::{CheckResult, PrStatus, ReviewState},
    ci::{approval::WaitingRun, checks::CheckLog},
    items::{
        action::MergeMethod, item::ItemState, link::ItemKind, reaction::Reaction,
        reference::ItemRef,
    },
    numbers::CommentId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ItemView {
    pub url: ItemRef,
    pub kind: ItemKind,
    #[serde(flatten)]
    pub details: Option<Details>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_logs: Vec<CheckLog>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Details {
    pub number: u64,
    pub title: String,
    pub state: ItemState,
    pub author: String,
    pub created_at: String,
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub milestone: Option<String>,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PrDetails>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments: Option<Vec<Comment>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviews: Option<Vec<Review>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<IssueDependencies>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueDependencies {
    pub blocked_by: Vec<DependentItem>,
    pub blocks: Vec<DependentItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DependentItem {
    pub url: ItemRef,
    pub title: String,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrCommit {
    pub id: CommitId,
    pub subject: String,
    pub author: String,
}

/// A PR's commits, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ListedCommits {
    pub commits: Vec<PrCommit>,
    /// The most commits the forge lists, set when it listed that many, so
    /// the PR may have more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrDetails {
    pub head: BranchName,
    pub base: BranchName,
    pub draft: bool,
    pub merge_conflicts: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u64>,
    pub checks: Vec<CheckResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits: Option<Vec<PrCommit>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_runs: Vec<WaitingRun>,
    pub review: Option<ReviewState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewers: Vec<String>,
    #[serde(default)]
    pub auto_merge: Option<AutoMerge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AutoMerge {
    pub method: Option<MergeMethod>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Comment {
    pub id: CommentId,
    /// Its number among the posts of its issue or PR, as `pr42/post3`
    /// selects it; none until the item's comments are numbered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u32>,
    pub author: String,
    pub created_at: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
}

shoal_states::states!(SubmittedReviewState {
    Approved => "approved",
    ChangesRequested => "changes_requested",
    Commented => "commented",
    Dismissed => "dismissed",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Review {
    pub author: String,
    pub state: SubmittedReviewState,
    pub submitted_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<CommitId>,
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<ReviewComment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewComment {
    pub id: CommentId,
    /// Its number among the posts of its PR, as for a [`Comment`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u32>,
    pub thread: CommentId,
    pub author: String,
    pub created_at: String,
    pub path: String,
    pub line: Option<u64>,
    pub body: String,
    pub resolved: Option<bool>,
    /// Who resolved its thread, where the forge says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolver: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
}

impl PrDetails {
    pub fn record(&mut self, status: PrStatus, errors: &mut Vec<String>) {
        self.merge_conflicts = status.merge_conflicts;
        self.checks = status.checks;
        self.waiting_runs = status.waiting_runs;
        self.review = status.review;
        errors.extend(status.errors);
    }

    pub fn new(head: BranchName, base: BranchName, draft: bool) -> Self {
        Self {
            head,
            base,
            draft,
            merge_conflicts: None,
            behind: None,
            checks: Vec::new(),
            commits: None,
            commit_limit: None,
            waiting_runs: Vec::new(),
            review: None,
            reviewers: Vec::new(),
            auto_merge: None,
        }
    }

    pub fn read(head: &Value, base: &Value, draft: bool) -> Result<Self> {
        Ok(Self::new(
            head.as_str().context("PR has no head branch")?.into(),
            base.as_str().context("PR has no base branch")?.into(),
            draft,
        ))
    }
}
