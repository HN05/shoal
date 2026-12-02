//! What a review's row keeps as JSON beside its target: the model Shoal's
//! reviewer runs, and what posting the review to its PR did.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::records::Json;

use crate::{agent::ModelChoice, reviews::Posted};

shoal_store::stored_record! {
    /// The model and effort Shoal's reviewer runs, as a review's row keeps
    /// them.
    pub ModelRecord(StoredModel) in reviews.model;
    schema = crate::SCHEMA;
    samples = tests::models();
}

shoal_store::stored_record! {
    /// What posting a review to its PR did, as the review's row keeps it.
    pub PostedRecord(StoredPosted) in reviews.posted;
    schema = crate::SCHEMA;
    samples = tests::posted();
}

/// What a review's row keeps of a [`ModelChoice`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoredModel {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
}

/// The column of a model Shoal's reviewer runs with, none when it leaves
/// both to the tool.
pub(super) fn model_column(choice: &ModelChoice) -> Option<Json<ModelRecord>> {
    let ModelChoice { model, effort } = choice.clone();
    (model.is_some() || effort.is_some()).then(|| Json::new(StoredModel { model, effort }))
}

/// The model a review's column keeps.
pub(super) fn read_model(stored: Json<ModelRecord>) -> ModelChoice {
    let StoredModel { model, effort } = stored.into_inner();
    ModelChoice { model, effort }
}

/// What a review's row keeps of a [`Posted`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "posted", rename_all = "snake_case", deny_unknown_fields)]
pub enum StoredPosted {
    Posted { url: String },
    Failed { error: String },
}

/// The column of what posting a review did.
pub(super) fn posted_column(posted: &Posted) -> Json<PostedRecord> {
    Json::new(match posted.clone() {
        Posted::Posted { url } => StoredPosted::Posted { url },
        Posted::Failed { error } => StoredPosted::Failed { error },
    })
}

/// What posting a review did, as its column keeps it.
pub(super) fn read_posted(stored: Json<PostedRecord>) -> Posted {
    match stored.into_inner() {
        StoredPosted::Posted { url } => Posted::Posted { url },
        StoredPosted::Failed { error } => Posted::Failed { error },
    }
}

#[cfg(test)]
mod tests;
