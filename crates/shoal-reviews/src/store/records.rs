//! What a review's row keeps as JSON beside its target: the model Shoal's
//! reviewer runs, what posting the review to its PR did, and the rest of
//! the review that no column holds.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_refs::CommitId;
use shoal_store::records::Json;

use crate::{
    agent::{Agent, ModelChoice},
    reviews::Posted,
};

shoal_store::stored_record! {
    /// A review's commits, times, reviewer, summary, canceller and session,
    /// beside its workspace, opener, lifecycle and verdict.
    pub(crate) ReviewRecord(StoredReview) in reviews.record;
    schema = crate::SCHEMA;
    samples = tests::reviews();
}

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

/// What a review's record keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredReview {
    pub created_at: UnixTime,
    /// The agent that reviews it, once one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<Agent>,
    /// The commit it covers, and the one that commit is compared with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<CommitId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The workspace whose process cancelled it, whose agents are not told
    /// about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_by: Option<SpaceId>,
    /// Whether protection stopped its run, so it waits for healthy readings
    /// before it runs again, through a daemon restart too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_for_recovery: bool,
    /// The reviewer's session, which later reviews of its subject continue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
}

impl StoredReview {
    /// The record of a review created at `now`.
    pub(crate) fn new(now: UnixTime) -> Self {
        Self {
            created_at: now,
            reviewer: None,
            head: None,
            base: None,
            started_at: None,
            ended_at: None,
            summary: None,
            cancelled_by: None,
            waits_for_recovery: false,
            session: None,
        }
    }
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
