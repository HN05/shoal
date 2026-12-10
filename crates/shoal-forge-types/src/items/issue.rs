use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{items::reference::ItemRef, numbers::IssueNumber};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueDetails {
    pub number: IssueNumber,
    pub url: ItemRef,
    pub title: String,
    pub details: String,
    pub labels: Vec<String>,
    pub comments: Option<u64>,
}
