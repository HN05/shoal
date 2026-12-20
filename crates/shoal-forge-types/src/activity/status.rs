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
        }
    }

    pub fn failed(url: crate::items::reference::ItemRef, error: &anyhow::Error) -> Self {
        Self {
            errors: vec![format!("{error:#}")],
            ..Self::new(url, None)
        }
    }
}
