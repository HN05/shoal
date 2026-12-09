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
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct IssueWorkers {
    pub url: ItemRef,
    pub workers: Vec<Worker>,
}
