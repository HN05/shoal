//! What `shoal view` prints.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::forge::{activity::view::ItemView, ci::run_view::RunView, items::link::LinkKind};
use shoal_protocol::{links::issue::Worker, model::Relation, reviews::Review};

/// What `shoal view` shows of one selected item.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Shown {
    Item(ShownItem),
    Run(ShownRun),
    Review(ShownReview),
}

/// An issue or PR as the forge reports it, with the relations under which
/// the space links it and the other spaces that work an issue.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ShownItem {
    #[serde(flatten)]
    pub view: Box<ItemView>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<Worker>,
}

/// The workspace's latest local review.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ShownReview {
    pub kind: String,
    #[serde(flatten)]
    pub review: Box<Review>,
}

/// A linked CI run, as `view ci` shows it, or why it could not be read.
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
