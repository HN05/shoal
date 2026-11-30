//! What `shoal view` reads through the daemon: the items a selection named,
//! with the views of its issues and PRs.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    forge::{activity::view::ItemView, items::reference::ItemRef},
    links::issue::Worker,
    model::SelectedItem,
};

/// The items a selection named, in order, and the views of the issues and
/// PRs among them, in the same order.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Viewed {
    pub items: Vec<SelectedItem>,
    pub views: Vec<ItemView>,
    /// The other spaces that work each issue among the items that some do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<IssueWorkers>,
}

/// The other spaces that work the issue `url`, on any machine.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct IssueWorkers {
    pub url: ItemRef,
    pub workers: Vec<Worker>,
}
