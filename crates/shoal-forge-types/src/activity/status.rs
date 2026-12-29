use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_refs::CommitId;

use crate::{
    ci::{approval::WaitingRun, check_state::CheckState},
    items::item::ItemState,
};

shoal_states::states!(ReviewState {
    Unreviewed => "none",
    Commented => "commented",
    Approved => "approved",
    ChangesRequested => "changes_requested",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrStatus {
    pub url: crate::items::reference::ItemRef,
    pub state: Option<ItemState>,
    pub merge_conflicts: Option<bool>,
    pub checks: Vec<CheckResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_runs: Vec<WaitingRun>,
    pub review: Option<ReviewState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    #[serde(skip)]
    pub head: Option<CommitId>,
    /// Which of `errors` left what unread.
    #[serde(skip)]
    pub failed: FailedReads,
}

/// The reads that make up a PR's status. Its state and conflicts come with
/// the PR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StatusRead {
    Pull,
    Checks,
    Reviews,
}

/// Why each read that failed did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FailedReads(BTreeMap<StatusRead, String>);

impl FailedReads {
    /// Why what `read` gives is unknown. Without the PR, nothing is known.
    pub fn why(&self, read: StatusRead) -> Option<&str> {
        (self.0.get(&StatusRead::Pull))
            .or_else(|| self.0.get(&read))
            .map(String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CheckResult {
    pub name: String,
    #[serde(deserialize_with = "crate::ci::check_state::saved")]
    pub result: CheckState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl PrStatus {
    pub fn new(url: crate::items::reference::ItemRef, state: Option<ItemState>) -> Self {
        Self {
            url,
            state,
            merge_conflicts: None,
            checks: Vec::new(),
            waiting_runs: Vec::new(),
            review: None,
            errors: Vec::new(),
            head: None,
            failed: FailedReads::default(),
        }
    }

    pub fn failed(url: crate::items::reference::ItemRef, error: &anyhow::Error) -> Self {
        let mut status = Self::new(url, None);
        status.fail(StatusRead::Pull, format!("{error:#}"));
        status
    }

    pub fn fail(&mut self, read: StatusRead, error: String) {
        self.errors.push(error.clone());
        self.failed.0.insert(read, error);
    }
}
