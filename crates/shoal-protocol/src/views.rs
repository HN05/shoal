use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    forge::{activity::view::ItemView, items::reference::ItemRef},
    links::issue::Worker,
    model::SelectedItem,
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Viewed {
    pub items: Vec<SelectedItem>,
    pub views: Vec<ItemView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<IssueWorkers>,
    /// The selector of each item of a repository that a machine registers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selectors: Vec<ItemSelector>,
}

/// How the reader names the issue, PR or CI run at `url`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ItemSelector {
    pub url: ItemRef,
    pub selector: shoal_selectors::Selector,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct IssueWorkers {
    pub url: ItemRef,
    pub workers: Vec<Worker>,
}
