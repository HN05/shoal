use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::forge::{activity::view::ItemView, ci::run_view::RunView, items::link::LinkKind};
use shoal_protocol::{links::issue::Worker, model::Relation, reviews::Review};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Shown {
    Item(ShownItem),
    Run(ShownRun),
    Review(ShownReview),
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ShownItem {
    #[serde(flatten)]
    pub view: Box<ItemView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<Worker>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ShownReview {
    pub kind: String,
    #[serde(flatten)]
    pub review: Box<Review>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ShownRun {
    pub kind: LinkKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    #[serde(flatten)]
    pub read: RunRead,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RunRead {
    Read(Box<RunView>),
    Failed { url: String, errors: Vec<String> },
}
